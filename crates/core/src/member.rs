//! 會員中心名片（唯讀）：個人名片、段位、登入資料與權益。
//!
//! 只呼叫官網前端使用的 GET 路由，不寫入、不領取；結果不含任何憑證。官網欄位對應見
//! [references/protocol.md](../../../references/protocol.md#會員名片)。

use chrono::{DateTime, Datelike, FixedOffset};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::api::{Lookup, id_text};
use crate::benefits::verify_identity;
use crate::{Client, Error, Result, ServerReply, Session, Site, parse_time, taipei};

const SITE: Site = Site::Vip;
const CARD: &str = "/activity/vip-card";
const HOME: &str = "/activity/home-page";
const REFERRAL: &str = "/activity/referral/home";
const UPSTREAM_MILESTONE: &str = "/activity/referral/upstream-milestone";
const DOWNSTREAM_MILESTONE: &str = "/activity/referral/milestone";
/// 單一文字欄位的長度上限；超過視為格式異常而略過。
const MAX_TEXT: usize = 256;
/// 名片明細的列數上限。
const MAX_ROWS: usize = 64;
/// 單項權益列出的獎勵數量上限。
const MAX_PRIZES: usize = 16;
/// 官方頭像 CDN 網域；頭像必須是此網域下的 https 網址。
const AVATAR_DOMAIN: &str = "easebar.com";
/// 官網在名片沒有段位資料時顯示的提示。
const RANK_EXPIRED: &str = "未提供（官網顯示：目前階段已過期，請重新登入遊戲獲得最新數據）";

/// 會員中心名片。缺少或格式不符的資料一律略過，不填預設值。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemberProfile {
    /// 角色名稱。
    pub role_name: Option<String>,
    /// 角色 ID；來自已通過身份核對的 session。
    pub role_id: Option<String>,
    /// 伺服器名稱。
    pub server_name: Option<String>,
    /// 流派（名片的 job_name）。
    pub school: Option<String>,
    /// 幫會（名片的 gang）。
    pub guild: Option<String>,
    /// 頭像圖片網址；只接受官方 easebar CDN 的 https 網址。
    pub avatar: Option<String>,
    /// 個人簽名，已去除遊戲色碼。
    pub signature: Option<String>,
    /// 會員稱號。
    pub vip_title: Option<String>,
    /// 名片的其他資料，依序為 (名稱, 內容)。
    pub details: Vec<(String, String)>,
    /// 權益明細，每項為 (名稱, 狀態與獎勵)。取得失敗時只有一列「權益查詢」說明原因。
    pub benefits: Vec<(String, String)>,
    /// 攜友摘要，每項為 (名稱, 內容)。取得失敗時有一列「攜友查詢」說明原因；未參加的身分沒有對應的列。
    pub friends: Vec<(String, String)>,
    /// 目前可領取的項目數：禮包狀態為可領取或可補領差額，加上可領取的登入里程碑。
    pub claimable: Option<u64>,
}

/// 讀取目前角色的會員中心名片。
///
/// 先以共用帳號資訊核對 session 的帳號、角色、伺服器與活動，再讀名片。名片沒有角色 ID，
/// 所以名片的角色名稱與伺服器必須和已驗證的登入資料一致。
///
/// 權益來自首頁（home-page），攜友摘要來自攜友首頁（referral/home）。這兩個選用端點被拒絕
/// 或失敗時，名片其餘資料照常回傳，原因以狀態列放在該區（benefits 的「權益查詢」、
/// friends 的「攜友查詢」）。
///
/// # Errors
///
/// session 不是會員中心、身份不符、網站拒絕（登入失效）或回應格式改變時回傳錯誤。
pub fn fetch(client: &Client, session: &Session) -> Result<MemberProfile> {
    if !session.site.is_empty() && session.site != SITE.key() {
        return Err(Error::stop(format!(
            "會員名片只能使用 {SITE} 的登入，目前是 {}",
            session.site
        )));
    }
    let info = verify_identity(client, SITE, session)?;
    let login = info
        .get("channelExtra")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::stop("身份資料格式改變，停止操作"))?;
    let card = client.get(SITE, session, CARD)?;

    let role_name = text(card.get("role_name"));
    let server_name = text(card.get("server_name"));
    let login_role = text(login.get("roleName"));
    let login_server = text(login.get("serverName"));
    agree("角色名稱", role_name.as_deref(), login_role.as_deref())?;
    agree("伺服器", server_name.as_deref(), login_server.as_deref())?;

    let mut profile = MemberProfile {
        role_name: role_name.or(login_role),
        role_id: session.role_id.clone(),
        server_name: server_name.or(login_server),
        school: text(card.get("job_name")),
        guild: text(card.get("gang")),
        avatar: avatar_url(card.get("avatar")),
        signature: card
            .get("personal_sign")
            .and_then(Value::as_str)
            .and_then(plain_sign),
        vip_title: text(card.get("vip_title")),
        details: card_details(&card, login),
        ..MemberProfile::default()
    };
    match optional(client, session, HOME) {
        Ok(home) => apply_home(&mut profile, &home),
        Err(status) => profile.benefits.push(("權益查詢".to_owned(), status)),
    }
    match optional(client, session, REFERRAL) {
        Ok(referral) => apply_referral(client, session, &mut profile, &referral),
        Err(status) => profile.friends.push(("攜友查詢".to_owned(), status)),
    }
    Ok(profile)
}

/// 名片欄位必須與已驗證的登入資料一致；其中一方沒有該欄位時無從比對。
fn agree(field: &str, card: Option<&str>, login: Option<&str>) -> Result<()> {
    match (card, login) {
        (Some(card), Some(login)) if card != login => Err(Error::stop(format!(
            "名片的{field}與已驗證的登入身份不符，停止顯示"
        ))),
        _ => Ok(()),
    }
}

/// 不重複的 (名稱, 內容) 列，數量有上限；沒有內容的欄位不加入。
#[derive(Default)]
struct Rows(Vec<(String, String)>);

impl Rows {
    fn add(&mut self, label: &str, value: Option<String>) {
        let Some(value) = value else { return };
        if self.0.len() < MAX_ROWS && !self.0.iter().any(|(l, v)| l == label && *v == value) {
            self.0.push((label.to_owned(), value));
        }
    }

    /// 已有同名的列時不再加入，避免首頁的數值蓋過或重複名片的。
    fn add_missing(&mut self, label: &str, value: Option<String>) {
        if !self.0.iter().any(|(l, _)| l == label) {
            self.add(label, value);
        }
    }
}

/// 名片的其他資料：會員等級、累計登入、稱謂、標題、資訊項、賽季與段位，以及登入資料附帶的角色欄位。
fn card_details(card: &Map<String, Value>, login: &Map<String, Value>) -> Vec<(String, String)> {
    let mut rows = Rows::default();
    rows.add("會員等級", number(card.get("vip_level")));
    rows.add("累計登入天數", number(card.get("login_days")));
    rows.add("名片稱謂", text(card.get("appellation")));
    rows.add("名片標題", text(card.get("title")));
    for (label, value) in info_items(card.get("info_items")) {
        rows.add(&label, Some(value));
    }
    rows.add("賽季", text(card.get("season_name")));
    match card.get("rank_badge") {
        Some(Value::Array(badge)) => {
            for (label, value) in ranks(badge) {
                rows.add(&label, Some(value));
            }
        }
        Some(Value::Null) | None => rows.add("段位", Some(RANK_EXPIRED.to_owned())),
        Some(_) => {}
    }
    // 登入資料的 0 是尚未填入，不當作等級或職業。
    rows.add(
        "角色等級（登入資料）",
        count(login.get("level"))
            .filter(|n| *n > 0)
            .map(|n| n.to_string()),
    );
    rows.add(
        "職業編號（登入資料）",
        count(login.get("jobId"))
            .filter(|n| *n > 0)
            .map(|n| n.to_string()),
    );
    rows.add("暱稱（登入資料）", text(login.get("nickname")));
    rows.0
}

/// 名片 info_items：每項 {label, value}，名稱沿用官網的分類。
fn info_items(value: Option<&Value>) -> Vec<(String, String)> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let item = item.as_object()?;
            Some((
                text(item.get("label"))?,
                text(item.get("value")).or_else(|| number(item.get("value")))?,
            ))
        })
        .take(MAX_ROWS)
        .collect()
}

/// 名片 rank_badge：玩法為分類，段位名稱為內容，並保留 level 與 sub_level。
fn ranks(badge: &[Value]) -> Vec<(String, String)> {
    badge
        .iter()
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            let (level, sub) = (count(entry.get("level")), count(entry.get("sub_level")));
            let grade = match (level, sub) {
                (Some(level), Some(sub)) if level == 0 || sub > 0 => {
                    Some(format!("等級 {level}，子等級 {sub}"))
                }
                (Some(level), _) => Some(format!("等級 {level}")),
                (None, Some(sub)) => Some(format!("子等級 {sub}")),
                (None, None) => None,
            };
            let value = match (text(entry.get("level_name")), grade) {
                (Some(name), Some(grade)) => format!("{name}（{grade}）"),
                (Some(name), None) => name,
                (None, Some(grade)) => grade,
                (None, None) => return None,
            };
            let label = text(entry.get("gameplay_name"))
                .map_or_else(|| "段位".to_owned(), |gameplay| format!("段位・{gameplay}"));
            Some((label, value))
        })
        .collect()
}

/// 選用端點：成功回傳 data；被拒絕或失敗時回傳可直接呈現的狀態文字，名片其餘資料照常保留。
fn optional(
    client: &Client,
    session: &Session,
    path: &str,
) -> std::result::Result<Map<String, Value>, String> {
    match client.lookup(SITE, session, path) {
        Ok(Lookup::Data(data)) => Ok(data),
        Ok(Lookup::Refused(reply)) => Err(refusal(&reply)),
        Err(error) => Err(failure(&error)),
    }
}

fn refusal(reply: &ServerReply) -> String {
    let code = reply
        .code
        .map_or_else(|| "?".to_owned(), |code| code.to_string());
    match reply.message.as_deref().and_then(tidy) {
        Some(message) => format!("未取得：網站拒絕（code={code}）：{message}"),
        None => format!("未取得：網站拒絕（code={code}）"),
    }
}

fn failure(error: &Error) -> String {
    match error {
        Error::Request { reason, .. } => format!("未取得：請求失敗（{reason}）"),
        other => format!("未取得：{other}"),
    }
}

/// 權益一項：名稱、狀態與獎勵，以及目前是否可領取。
struct Item {
    label: String,
    value: String,
    claimable: bool,
}

/// 把首頁的權益與里程碑併入名片。首頁的角色名稱與已驗證身份不同時整份不採用。
fn apply_home(profile: &mut MemberProfile, home: &Map<String, Value>) {
    let name = text(home.get("role_name"));
    if name.is_some() && profile.role_name.is_some() && name != profile.role_name {
        profile.benefits.push((
            "權益查詢".to_owned(),
            "未採用：首頁的角色名稱與已驗證的登入身份不符".to_owned(),
        ));
        return;
    }
    profile.vip_title = profile
        .vip_title
        .take()
        .or_else(|| text(home.get("vip_title")));
    profile.avatar = profile
        .avatar
        .take()
        .or_else(|| avatar_url(home.get("avatar")));
    let mut details = Rows(std::mem::take(&mut profile.details));
    details.add_missing("會員等級", number(home.get("vip_level")));
    details.add("下一會員等級", text(home.get("next_level_name")));
    profile.details = details.0;

    let gifts = gift_items(home.get("benefits"));
    let milestones = milestone_items(home.get("milestones"));
    let counted = gifts.is_some() || milestones.is_some();
    let items: Vec<Item> = gifts.into_iter().chain(milestones).flatten().collect();
    // 可領取數以已辨識的狀態計算，與領取流程判斷的項目一致；沒有項目清單時才採用網站給的總數。
    profile.claimable = if counted {
        Some(items.iter().filter(|item| item.claimable).count() as u64)
    } else {
        count(home.get("claimable_benefit_count"))
    };
    let mut rows = Rows::default();
    rows.add(
        "登入里程碑進度",
        number(home.get("login_count")).map(|days| format!("已累計登入 {days} 天")),
    );
    rows.add(
        "已解鎖權益",
        count(home.get("unlocked_benefit_count"))
            .zip(count(home.get("total_benefit_count")))
            .map(|(unlocked, total)| format!("{unlocked} / {total}")),
    );
    for item in items {
        rows.add(&item.label, Some(item.value));
    }
    profile.benefits = rows.0;
}

/// 攜友首頁的基本摘要：活動狀態、身分、邀請人數、返利總額與抽獎次數。
fn friend_rows(home: &Map<String, Value>) -> Vec<(String, String)> {
    let mut rows = Rows::default();
    rows.add("本期活動", referral_period(home));
    rows.add(
        "大神身分",
        flag(home.get("is_upstream"), "已開啟", "未開啟"),
    );
    rows.add(
        "小芽身分",
        home.get("my_upstream")
            .and_then(Value::as_object)
            .and_then(|upstream| flag(upstream.get("is_bound"), "已綁定大神", "未綁定")),
    );
    rows.add(
        "已邀請小芽",
        number(home.get("downstream_count")).map(|n| format!("{n} 人")),
    );
    rows.add("我的返利", number(home.get("rebate_total")));
    rows.add(
        "攜友抽獎次數",
        home.get("lottery")
            .and_then(Value::as_object)
            .and_then(|lottery| number(lottery.get("remaining")))
            .map(|n| format!("餘 {n} 次")),
    );
    rows.0
}

fn flag(value: Option<&Value>, yes: &str, no: &str) -> Option<String> {
    value?
        .as_bool()
        .map(|on| (if on { yes } else { no }).to_owned())
}

/// 攜友活動本期的進行狀態。時間欄位的單位不影響比較；缺少必要欄位時不下結論。
fn referral_period(home: &Map<String, Value>) -> Option<String> {
    let now = count(home.get("now"))?;
    let (start, end) = (count(home.get("start_time")), count(home.get("end_time")));
    let settle = count(home.get("settle_end_time"));
    let state = if end.is_some_and(|end| now > end) {
        if settle.is_some_and(|settle| now < settle) {
            "本期已結束，返利結算中"
        } else {
            "本期已結束"
        }
    } else if start.is_some_and(|start| now < start) {
        "尚未開始"
    } else if start.is_some() && end.is_some() {
        "進行中"
    } else {
        return None;
    };
    Some(state.to_owned())
}

/// 攜友摘要。只讀自己的資料：不讀隊員與大神的名單，也不含邀請碼。
///
/// 官網依活動身分顯示里程碑與返利，這裡照同樣的條件讀取：大神讀大神里程碑與返利結算，
/// 小芽讀小芽里程碑，未參加的身分不送出請求也不加列。攜友首頁只讀取目前登入者；數字角色編號可再與 UID 核對，活動專用的不透明識別值無法與 UID 比對。
fn apply_referral(
    client: &Client,
    session: &Session,
    profile: &mut MemberProfile,
    referral: &Map<String, Value>,
) {
    let role = id_text(referral.get("role_id"))
        .filter(|id| !id.is_empty() && id != "0" && id.bytes().all(|b| b.is_ascii_digit()));
    if role.is_some() && role != session.role_id {
        profile.friends.push((
            "攜友查詢".to_owned(),
            "未採用：攜友首頁的角色與已驗證的登入身份不符".to_owned(),
        ));
        return;
    }
    let mut rows = Rows(friend_rows(referral));
    let ended = referral_ended(referral);
    let upstream = referral.get("is_upstream").and_then(Value::as_bool) == Some(true);
    let bound = referral
        .get("my_upstream")
        .and_then(Value::as_object)
        .and_then(|upstream| upstream.get("is_bound"))
        .and_then(Value::as_bool)
        == Some(true);
    if upstream {
        let data = optional(client, session, UPSTREAM_MILESTONE);
        milestone_rows(&mut rows, &UPSTREAM, data, ended);
        rows.add("返利結算", rebate_state(referral));
    }
    if bound {
        let data = optional(client, session, DOWNSTREAM_MILESTONE);
        milestone_rows(&mut rows, &DOWNSTREAM, data, ended);
    }
    profile.friends = rows.0;
}

/// 官網里程碑區塊的欄位：大神以完成人數計，小芽以積分計。
struct Track {
    who: &'static str,
    unit: &'static str,
    /// 各階段門檻的欄位名稱。
    need: &'static str,
    /// 目前進度的欄位名稱。
    current: &'static str,
    /// 門檻為 0 時官網的說法；沒有則照數字顯示。
    free: Option<&'static str>,
}

const UPSTREAM: Track = Track {
    who: "大神",
    unit: "人",
    need: "brought_count",
    current: "brought_count",
    free: None,
};

const DOWNSTREAM: Track = Track {
    who: "小芽",
    unit: "分",
    need: "required_score",
    current: "total_score",
    free: Some("加入隊伍"),
};

/// 里程碑的一個階段；欄位缺少的數字與官網一樣視為 0 或否。
struct Tier {
    need: u64,
    claimed: bool,
    claimable: bool,
}

/// 里程碑進度與待領獎勵。取得失敗時以狀態列取代；沒有階段清單時不加待領獎勵。
fn milestone_rows(
    rows: &mut Rows,
    track: &Track,
    data: std::result::Result<Map<String, Value>, String>,
    ended: bool,
) {
    let who = track.who;
    let data = match data {
        Ok(data) => data,
        Err(status) => {
            rows.add(&format!("{who}里程碑"), Some(status));
            return;
        }
    };
    let tiers: Vec<Tier> = match data.get("list") {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(Value::as_object)
            .map(|tier| Tier {
                need: count(tier.get(track.need)).unwrap_or(0),
                claimed: truthy(tier.get("claimed")),
                claimable: truthy(tier.get("claimable")),
            })
            .take(MAX_ROWS)
            .collect(),
        _ => Vec::new(),
    };
    let unit = track.unit;
    let progress = match (count(data.get(track.current)), tiers.last()) {
        (Some(now), Some(top)) => Some(format!("{now} / {} {unit}", top.need)),
        (Some(now), None) => Some(format!("{now} {unit}")),
        (None, _) => None,
    };
    let stages = (!tiers.is_empty()).then(|| {
        let claimed = tiers.iter().filter(|tier| tier.claimed).count();
        format!("已領取 {claimed} / {} 階", tiers.len())
    });
    let summary = [progress, stages].into_iter().flatten().collect::<Vec<_>>();
    rows.add(
        &format!("{who}里程碑進度"),
        (!summary.is_empty()).then(|| summary.join("；")),
    );
    if tiers.is_empty() {
        return;
    }
    let pending: Vec<String> = tiers
        .iter()
        .filter(|tier| tier.claimable && !tier.claimed)
        .map(|tier| match (tier.need, track.free) {
            (0, Some(free)) => free.to_owned(),
            (need, _) => format!("{need} {unit}"),
        })
        .collect();
    // 官網在本期結束後，把尚未領取的階段一律顯示為「已結束」。
    let value = if ended {
        format!("本期已結束，{} 階未領取（官網標示為已結束）", pending.len())
    } else if pending.is_empty() {
        "0 階可領取".to_owned()
    } else {
        format!("{} 階可領取（{}）", pending.len(), pending.join("、"))
    };
    rows.add(&format!("{who}待領獎勵"), Some(value));
}

/// 與官網的 !! 相同：布林值或非 0 的數字為真，其他一律為假。
fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(on)) => *on,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        _ => false,
    }
}

/// 官網以現在晚於本期結束或抽獎使用期限，判斷本期已結束、未領取的階段不能再領。
fn referral_ended(home: &Map<String, Value>) -> bool {
    let Some(now) = count(home.get("now")) else {
        return false;
    };
    [home.get("end_time"), home.get("extra_lottery_expire_time")]
        .into_iter()
        .filter_map(count)
        .any(|limit| now > limit)
}

/// 大神返利的結算狀態與發放日期，判斷與官網相同：本期結束前實時累計，結束後依結算期限分為結算中與已結算。
fn rebate_state(home: &Map<String, Value>) -> Option<String> {
    let (now, end) = (count(home.get("now"))?, count(home.get("end_time"))?);
    let settle = count(home.get("settle_end_time"));
    let date = settle
        .and_then(|settle| stamp_time(i64::try_from(settle).ok()?))
        .filter(|when| when.year() >= 2000)
        .map(|when| when.format("%Y-%m-%d").to_string());
    Some(if now <= end {
        match date {
            Some(date) => format!("實時累計中，{date} 統一發放至遊戲內郵件"),
            None => "實時累計中，賽季結束後統一發放至遊戲內郵件".to_owned(),
        }
    } else {
        match (settle, date) {
            (Some(settle), Some(date)) if now < settle => {
                format!("結算中，將於 {date} 後陸續發放至遊戲內郵件")
            }
            (Some(_), Some(date)) => format!("已結算，已於 {date} 後陸續發放至遊戲內郵件"),
            _ => "本期已結束".to_owned(),
        }
    })
}

fn gift_items(value: Option<&Value>) -> Option<Vec<Item>> {
    let Value::Array(list) = value? else {
        return None;
    };
    Some(list.iter().filter_map(gift).take(MAX_ROWS).collect())
}

fn milestone_items(value: Option<&Value>) -> Option<Vec<Item>> {
    let Value::Array(list) = value? else {
        return None;
    };
    Some(list.iter().filter_map(milestone).take(MAX_ROWS).collect())
}

/// 禮包：gift_type 為分類（日、週、月、賽季），status 為領取狀態。
fn gift(row: &Value) -> Option<Item> {
    let row = row.as_object()?;
    let kind = count(row.get("gift_type"));
    let kind_name = kind.and_then(gift_type);
    let status = count(row.get("status"));
    let label = text(row.get("gift_name"))
        .or_else(|| kind_name.map(str::to_owned))
        .or_else(|| kind.map(|kind| format!("禮包 {kind}")))?;
    let next_rewards =
        prizes(row.get("next_rewards")).or_else(|| text(row.get("next_reward_desc")));
    let next = match (text(row.get("next_level_name")), next_rewards) {
        (Some(level), Some(rewards)) => Some(format!("{level}（{rewards}）")),
        (Some(only), None) | (None, Some(only)) => Some(only),
        (None, None) => None,
    };
    let value = segments([
        ("類型", kind_name.map(str::to_owned)),
        ("狀態", status.map(gift_status)),
        (
            "獎勵",
            prizes(row.get("rewards")).or_else(|| text(row.get("reward_desc"))),
        ),
        ("解鎖等級", text(row.get("vip_level_name"))),
        ("上次領取", claim_time(row.get("claim_time"))),
        ("下一級", next),
    ])?;
    Some(Item {
        label,
        value,
        claimable: matches!(status, Some(2 | 4)),
    })
}

/// 登入里程碑：login_count 為天數，status 為領取狀態。
fn milestone(row: &Value) -> Option<Item> {
    let row = row.as_object()?;
    let days = count(row.get("login_count"))?;
    let status = count(row.get("status"));
    let value = segments([
        ("狀態", status.map(milestone_status)),
        (
            "獎勵",
            prizes(row.get("rewards")).or_else(|| text(row.get("reward_desc"))),
        ),
    ])?;
    Some(Item {
        label: format!("登入 {days} 天獎勵"),
        value,
        claimable: status == Some(2),
    })
}

/// 官網的禮包分類名稱。
fn gift_type(kind: u64) -> Option<&'static str> {
    Some(match kind {
        1 => "日禮包",
        2 => "週禮包",
        3 => "月禮包",
        4 => "賽季禮包",
        _ => return None,
    })
}

/// 禮包狀態：1 未解鎖、2 可領取、3 已領取、4 可補領差額；其他數值照實顯示。
fn gift_status(status: u64) -> String {
    match status {
        1 => "未解鎖".to_owned(),
        2 => "可領取".to_owned(),
        3 => "已領取".to_owned(),
        4 => "可補領差額".to_owned(),
        other => format!("狀態碼 {other}"),
    }
}

/// 里程碑狀態：1 未解鎖、2 可領取、3 已領取；其他數值照實顯示。
fn milestone_status(status: u64) -> String {
    match status {
        1 => "未解鎖".to_owned(),
        2 => "可領取".to_owned(),
        3 => "已領取".to_owned(),
        other => format!("狀態碼 {other}"),
    }
}

/// 「名稱：內容」以分號相連；全部沒有內容時回傳 None。
fn segments<const N: usize>(parts: [(&str, Option<String>); N]) -> Option<String> {
    let line = parts
        .into_iter()
        .filter_map(|(name, value)| Some(format!("{name}：{}", value?)))
        .collect::<Vec<_>>()
        .join("；");
    (!line.is_empty()).then_some(line)
}

/// 獎勵清單，格式與官網相同：名稱×數量，以「、」相連。
fn prizes(value: Option<&Value>) -> Option<String> {
    let Value::Array(list) = value? else {
        return None;
    };
    let names: Vec<String> = list
        .iter()
        .filter_map(|prize| {
            let prize = prize.as_object()?;
            let name = text(prize.get("prize_name"))?;
            let amount = number(prize.get("prize_count")).or_else(|| {
                text(prize.get("prize_count")).filter(|n| n.chars().all(|c| c.is_ascii_digit()))
            });
            Some(amount.map_or_else(|| name.clone(), |amount| format!("{name}×{amount}")))
        })
        .take(MAX_PRIZES)
        .collect();
    (!names.is_empty()).then(|| names.join("、"))
}

/// 領取時間，統一為台北時間；接受 RFC 3339、秒或毫秒時間戳。2000 年以前的值視為沒有紀錄。
fn claim_time(value: Option<&Value>) -> Option<String> {
    let when = match value? {
        Value::String(raw) => {
            let raw = raw.trim();
            match raw.parse::<i64>() {
                Ok(stamp) => stamp_time(stamp)?,
                Err(_) => match parse_time(raw) {
                    Some(time) => time.with_timezone(&taipei()),
                    None => return tidy(raw),
                },
            }
        }
        Value::Number(number) => stamp_time(number.as_i64()?)?,
        _ => return None,
    };
    (when.year() >= 2000).then(|| when.format("%Y-%m-%d %H:%M:%S").to_string())
}

fn stamp_time(stamp: i64) -> Option<DateTime<FixedOffset>> {
    let seconds = if stamp >= 100_000_000_000 {
        stamp / 1000
    } else {
        stamp
    };
    Some(DateTime::from_timestamp(seconds, 0)?.with_timezone(&taipei()))
}

/// 單行可顯示文字：空白與控制字元收斂成一個空格；空字串或過長視為沒有。
fn tidy(raw: &str) -> Option<String> {
    let line = raw
        .split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!line.is_empty() && line.chars().count() <= MAX_TEXT).then_some(line)
}

fn text(value: Option<&Value>) -> Option<String> {
    tidy(value?.as_str()?)
}

/// 非負整數；字串、小數與負數都不接受。
fn count(value: Option<&Value>) -> Option<u64> {
    value?.as_u64()
}

fn number(value: Option<&Value>) -> Option<String> {
    count(value).map(|n| n.to_string())
}

/// 官網名片顯示簽名時，去掉 #c<色碼>、#Color_Default 等 #標籤；規則與官網前端相同。
fn plain_sign(raw: &str) -> Option<String> {
    let mut plain = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '#'
            && chars
                .peek()
                .is_some_and(|n| n.is_ascii_alphabetic() || *n == '_')
        {
            while chars
                .next_if(|n| n.is_ascii_alphanumeric() || *n == '_')
                .is_some()
            {}
        } else {
            plain.push(c);
        }
    }
    tidy(&plain)
}

/// 只接受官方 easebar CDN 的 https 網址：不含帳密、連接埠、空白或反斜線。
fn avatar_url(value: Option<&Value>) -> Option<String> {
    let url = value?.as_str()?.trim();
    let rest = url.strip_prefix("https://")?;
    if url.len() > 2048
        || url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return None;
    }
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let valid_host = host.split('.').all(|label| {
        !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    });
    let official = host
        .to_ascii_lowercase()
        .strip_suffix(AVATAR_DOMAIN)
        .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'));
    (valid_host && official).then(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;
    use crate::testing::{MockTransport, TestClock};
    use crate::{LOGIN_INFO_PATH, Method, Response};

    /// 測試用的網站回應。
    #[derive(Clone)]
    enum Reply {
        Data(Value),
        Refuse(i64, &'static str),
        Http(u16),
    }

    fn login(role: &str) -> Value {
        json!({
            "aid": "fake-aid", "activityName": SITE.activity(),
            "channelExtra": {"roleId": "fake-role", "serverId": "fake-server", "roleName": role,
                "serverName": "緣定今生", "level": 88, "jobId": 3, "nickname": ""}
        })
    }

    fn card() -> Value {
        json!({
            "role_name": "某某", "server_name": "緣定今生", "job_name": "神相", "gang": "清風寨",
            "avatar": "https://hmt.res.easebar.com/a/b.png",
            "personal_sign": "#cffffff所有江湖偶遇，都是宿命相逢#Color_Default",
            "vip_title": "閒雲自在", "vip_level": 1, "login_days": 365, "season_name": "S2 關山飛鴻",
            "appellation": "江湖俠客", "title": "",
            "rank_badge": [
                {"gameplay_name": "副本", "level_name": "傳說段位", "level": 6, "sub_level": 0},
                {"gameplay_name": "戰場", "level_name": "宗師段位", "level": 0, "sub_level": 3}
            ]
        })
    }

    fn home() -> Value {
        json!({
            "vip_level": 1, "vip_title": "首頁稱號", "role_name": "某某", "next_level_name": "放歌清宵",
            "avatar": "https://hmt.res.easebar.com/home.png",
            "login_count": 120, "total_benefit_count": 4, "unlocked_benefit_count": 3,
            "claimable_benefit_count": 9,
            "benefits": [
                {"gift_type": 1, "gift_name": "日禮包", "status": 2, "claim_time": 0,
                 "vip_level_name": "閒雲自在", "reward_desc": "元寶",
                 "rewards": [{"prize_name": "元寶", "prize_count": 100, "prize_icon": "https://x.example/i.png"}],
                 "next_level_name": "放歌清宵", "next_reward_desc": "元寶×200",
                 "next_rewards": [{"prize_name": "元寶", "prize_count": 200}]},
                {"gift_type": 2, "gift_name": "週禮包", "status": 3, "claim_time": "2026-12-07T05:10:00+08:00",
                 "reward_desc": "活力散", "rewards": [], "next_level_name": "", "next_reward_desc": "",
                 "next_rewards": []},
                {"gift_type": 3, "gift_name": "", "status": 1, "vip_level_name": "憑欄聽雨", "reward_desc": "月禮"},
                {"gift_type": 4, "gift_name": "賽季禮包", "status": 4, "claim_time": 1765000000,
                 "rewards": [{"prize_name": "紋玉", "prize_count": "3"}]}
            ],
            "milestones": [
                {"login_count": 7, "status": 3, "reward_desc": "七日",
                 "rewards": [{"prize_name": "元寶", "prize_count": 10}]},
                {"login_count": 30, "status": 2, "reward_desc": "三十日", "rewards": []},
                {"login_count": 100, "status": 1, "reward_desc": "", "rewards": []}
            ]
        })
    }

    fn referral() -> Value {
        json!({
            "start_time": 1_795_000_000, "now": 1_797_000_000, "end_time": 1_800_000_000,
            "extra_lottery_expire_time": 1_801_000_000, "settle_end_time": 1_802_000_000,
            "is_upstream": true, "my_upstream": {"is_bound": false, "upstream_role_name": "隱藏的名字"},
            "downstream_count": 3, "downstream_locked": false, "rebate_total": 1280,
            "lottery": {"can_get_lottery_count": true, "next_season_extra": 1, "remaining": 2},
            "invite_code": "INVITE-ABC123", "role_id": "fake-role", "has_red_dot": true
        })
    }

    /// 同一份攜友首頁，只改指定的欄位。
    fn referral_with(changes: Value) -> Value {
        let mut base = referral();
        for (key, value) in changes.as_object().expect("物件") {
            base[key] = value.clone();
        }
        base
    }

    fn upstream_milestone() -> Value {
        json!({
            "brought_count": 3,
            "list": [
                {"brought_count": 1, "level": 1, "prize_id": 11, "claimable": false, "claimed": true},
                {"brought_count": 3, "level": 2, "prize_id": 12, "claimable": true, "claimed": false},
                {"brought_count": 5, "level": 3, "prize_id": 13, "claimable": false, "claimed": false},
                {"brought_count": 10, "level": 4, "prize_id": 14, "claimable": false, "claimed": false}
            ]
        })
    }

    fn downstream_milestone() -> Value {
        json!({
            "total_score": 120,
            "list": [
                {"milestone": 1, "prize_id": 21, "claimable": false, "claimed": true},
                {"required_score": 100, "milestone": 2, "prize_id": 22, "claimable": true, "claimed": false},
                {"required_score": 200, "milestone": 3, "prize_id": 23, "claimable": false, "claimed": false}
            ],
            "task_list": [{"task_id": 1, "name": "不讀取"}]
        })
    }

    fn standard(path: &str) -> Reply {
        match path {
            CARD => Reply::Data(card()),
            HOME => Reply::Data(home()),
            REFERRAL => Reply::Data(referral()),
            UPSTREAM_MILESTONE => Reply::Data(upstream_milestone()),
            DOWNSTREAM_MILESTONE => Reply::Data(downstream_milestone()),
            other => panic!("未預期的請求：{other}"),
        }
    }

    /// 登入資料固定回應，其餘路由由 routes 決定；所有請求都必須是唯讀的 GET。
    fn serve(
        login_role: &'static str,
        routes: impl Fn(&str) -> Reply + Send + Sync + 'static,
    ) -> (Client, Arc<MockTransport>) {
        let mock = Arc::new(MockTransport::new(move |req| {
            assert_eq!(req.method, Method::Get, "名片只做唯讀查詢");
            let reply = if req.url.ends_with(LOGIN_INFO_PATH) {
                Reply::Data(login(login_role))
            } else {
                routes(req.url.strip_prefix(SITE.api_base()).unwrap_or(&req.url))
            };
            let (status, body) = match reply {
                Reply::Data(data) => (200, json!({"code": 0, "message": "成功", "data": data})),
                Reply::Refuse(code, message) => {
                    (200, json!({"code": code, "message": message, "data": null}))
                }
                Reply::Http(status) => (status, Value::Null),
            };
            Ok(Response {
                status,
                set_cookies: Vec::new(),
                body: body.to_string(),
            })
        }));
        let clock = Arc::new(TestClock::at("2026-12-10T12:00:00+08:00"));
        (Client::new(mock.clone(), clock), mock)
    }

    fn find<'a>(rows: &'a [(String, String)], label: &str) -> Option<&'a str> {
        rows.iter()
            .find(|(name, _)| name == label)
            .map(|(_, value)| value.as_str())
    }

    fn rows(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items
            .iter()
            .map(|(label, value)| ((*label).to_owned(), (*value).to_owned()))
            .collect()
    }

    #[test]
    fn card_fields_and_login_extras_are_captured_without_defaults() {
        let (client, mock) = serve("某某", standard);
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(profile.role_name.as_deref(), Some("某某"));
        assert_eq!(profile.role_id.as_deref(), Some("fake-role"));
        assert_eq!(profile.server_name.as_deref(), Some("緣定今生"));
        assert_eq!(profile.school.as_deref(), Some("神相"));
        assert_eq!(profile.guild.as_deref(), Some("清風寨"));
        assert_eq!(
            profile.vip_title.as_deref(),
            Some("閒雲自在"),
            "名片的會員稱號優先於首頁"
        );
        assert_eq!(
            profile.signature.as_deref(),
            Some("所有江湖偶遇，都是宿命相逢")
        );
        assert_eq!(
            profile.avatar.as_deref(),
            Some("https://hmt.res.easebar.com/a/b.png")
        );
        let details = &profile.details;
        assert_eq!(find(details, "會員等級"), Some("1"));
        assert_eq!(find(details, "累計登入天數"), Some("365"));
        assert_eq!(find(details, "賽季"), Some("S2 關山飛鴻"));
        assert_eq!(find(details, "名片稱謂"), Some("江湖俠客"));
        assert_eq!(find(details, "下一會員等級"), Some("放歌清宵"));
        assert_eq!(find(details, "段位・副本"), Some("傳說段位（等級 6）"));
        assert_eq!(
            find(details, "段位・戰場"),
            Some("宗師段位（等級 0，子等級 3）")
        );
        assert_eq!(find(details, "角色等級（登入資料）"), Some("88"));
        assert_eq!(find(details, "職業編號（登入資料）"), Some("3"));
        assert_eq!(find(details, "名片標題"), None, "空 title 不呈現");
        assert_eq!(
            find(details, "暱稱（登入資料）"),
            None,
            "空 nickname 不呈現"
        );
        assert_eq!(
            profile.friends,
            rows(&[
                ("本期活動", "進行中"),
                ("大神身分", "已開啟"),
                ("小芽身分", "未綁定"),
                ("已邀請小芽", "3 人"),
                ("我的返利", "1280"),
                ("攜友抽獎次數", "餘 2 次"),
                ("大神里程碑進度", "3 / 10 人；已領取 1 / 4 階"),
                ("大神待領獎勵", "1 階可領取（3 人）"),
                ("返利結算", "實時累計中，2027-02-07 統一發放至遊戲內郵件"),
            ])
        );
        let shown = serde_json::to_string(&profile).expect("序列化");
        for private in ["INVITE-ABC123", "隱藏的名字", "fake-account-token"] {
            assert!(!shown.contains(private), "不應帶出 {private}");
        }
        assert_eq!(
            mock.calls().len(),
            5,
            "登入資料、名片、首頁、攜友首頁與大神里程碑"
        );
    }

    #[test]
    fn title_nickname_and_missing_fields_appear_only_when_present() {
        let mut changed = card();
        changed["title"] = json!("名片頭銜");
        changed["rank_badge"] = json!(null);
        for key in ["gang", "avatar", "personal_sign", "vip_title"] {
            changed.as_object_mut().expect("物件").remove(key);
        }
        let (client, _) = serve("某某", move |path| match path {
            CARD => Reply::Data(changed.clone()),
            HOME => Reply::Refuse(30001, "暫停服務"),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(find(&profile.details, "名片標題"), Some("名片頭銜"));
        assert_eq!(find(&profile.details, "段位"), Some(RANK_EXPIRED));
        assert_eq!(find(&profile.details, "段位・副本"), None);
        assert_eq!(
            (
                &profile.guild,
                &profile.avatar,
                &profile.signature,
                &profile.vip_title
            ),
            (&None, &None, &None, &None)
        );
    }

    #[test]
    fn home_page_keeps_each_benefit_and_milestone_with_category_status_and_rewards() {
        let (client, _) = serve("某某", standard);
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(
            profile.benefits,
            rows(&[
                ("登入里程碑進度", "已累計登入 120 天"),
                ("已解鎖權益", "3 / 4"),
                (
                    "日禮包",
                    "類型：日禮包；狀態：可領取；獎勵：元寶×100；解鎖等級：閒雲自在；下一級：放歌清宵（元寶×200）"
                ),
                (
                    "週禮包",
                    "類型：週禮包；狀態：已領取；獎勵：活力散；上次領取：2026-12-07 05:10:00"
                ),
                (
                    "月禮包",
                    "類型：月禮包；狀態：未解鎖；獎勵：月禮；解鎖等級：憑欄聽雨"
                ),
                (
                    "賽季禮包",
                    "類型：賽季禮包；狀態：可補領差額；獎勵：紋玉×3；上次領取：2025-12-06 13:46:40"
                ),
                ("登入 7 天獎勵", "狀態：已領取；獎勵：元寶×10"),
                ("登入 30 天獎勵", "狀態：可領取；獎勵：三十日"),
                ("登入 100 天獎勵", "狀態：未解鎖"),
            ])
        );
        assert_eq!(
            profile.claimable,
            Some(3),
            "日禮包、賽季補領與 30 天里程碑；不採用網站的總數 9"
        );
    }

    #[test]
    fn home_page_fills_only_what_the_card_lacks() {
        let mut bare = card();
        for key in ["avatar", "vip_title", "vip_level"] {
            bare.as_object_mut().expect("物件").remove(key);
        }
        let (client, _) = serve("某某", move |path| match path {
            CARD => Reply::Data(bare.clone()),
            HOME => Reply::Data(home()),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(profile.vip_title.as_deref(), Some("首頁稱號"));
        assert_eq!(
            profile.avatar.as_deref(),
            Some("https://hmt.res.easebar.com/home.png")
        );
        assert_eq!(find(&profile.details, "會員等級"), Some("1"));
    }

    #[test]
    fn claimable_falls_back_to_the_site_count_only_without_item_lists() {
        let (client, _) = serve("某某", |path| match path {
            CARD => Reply::Data(card()),
            HOME => Reply::Data(json!({"claimable_benefit_count": 2})),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(
            (profile.claimable, profile.benefits.is_empty()),
            (Some(2), true)
        );
        let (client, _) = serve("某某", |path| match path {
            CARD => Reply::Data(card()),
            HOME => Reply::Data(json!({"benefits": [], "milestones": []})),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(profile.claimable, Some(0));
    }

    #[test]
    fn optional_failures_keep_the_card_and_report_status() {
        for (reply, expected) in [
            (
                Reply::Refuse(30001, "活動未開放"),
                "未取得：網站拒絕（code=30001）：活動未開放",
            ),
            (Reply::Refuse(30002, ""), "未取得：網站拒絕（code=30002）"),
            (Reply::Http(502), "未取得：請求失敗（HTTP 502）"),
        ] {
            let (client, _) = serve("某某", move |path| match path {
                CARD => Reply::Data(card()),
                HOME => reply.clone(),
                other => standard(other),
            });
            let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應保留");
            assert_eq!(profile.school.as_deref(), Some("神相"));
            assert_eq!(profile.benefits, rows(&[("權益查詢", expected)]));
            assert_eq!(profile.claimable, None);
        }
    }

    #[test]
    fn home_page_of_another_role_is_not_used() {
        let (client, _) = serve("某某", |path| match path {
            CARD => Reply::Data(card()),
            HOME => {
                let mut other = home();
                other["role_name"] = json!("別人");
                Reply::Data(other)
            }
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應保留");
        assert_eq!(
            profile.benefits,
            rows(&[("權益查詢", "未採用：首頁的角色名稱與已驗證的登入身份不符")])
        );
        assert_eq!(profile.claimable, None);
        assert_eq!(profile.vip_title.as_deref(), Some("閒雲自在"));
        assert_eq!(find(&profile.details, "下一會員等級"), None);
    }

    #[test]
    fn referral_summary_is_partial_when_fields_are_missing() {
        for (data, expected) in [
            (
                json!({"downstream_count": 0}),
                rows(&[("已邀請小芽", "0 人")]),
            ),
            (
                json!({"is_upstream": false, "my_upstream": {"is_bound": true}}),
                rows(&[("大神身分", "未開啟"), ("小芽身分", "已綁定大神")]),
            ),
            (
                json!({"is_upstream": "yes", "downstream_count": -1, "rebate_total": 1.5}),
                rows(&[]),
            ),
            (json!({"my_upstream": null, "lottery": []}), rows(&[])),
        ] {
            let (client, _) = serve("某某", move |path| match path {
                REFERRAL => Reply::Data(data.clone()),
                DOWNSTREAM_MILESTONE => Reply::Data(json!({})),
                other => standard(other),
            });
            let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
            assert_eq!(profile.friends, expected);
        }
    }

    #[test]
    fn downstream_member_reports_score_progress_and_pending_tiers_without_upstream_rows() {
        let (client, mock) = serve("某某", |path| match path {
            REFERRAL => Reply::Data(referral_with(json!({
                "is_upstream": false, "my_upstream": {"is_bound": true}, "downstream_count": 0
            }))),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(
            profile.friends,
            rows(&[
                ("本期活動", "進行中"),
                ("大神身分", "未開啟"),
                ("小芽身分", "已綁定大神"),
                ("已邀請小芽", "0 人"),
                ("我的返利", "1280"),
                ("攜友抽獎次數", "餘 2 次"),
                ("小芽里程碑進度", "120 / 200 分；已領取 1 / 3 階"),
                ("小芽待領獎勵", "1 階可領取（100 分）"),
            ])
        );
        let asked = |route: &str| mock.calls().iter().any(|call| call.url.ends_with(route));
        assert!(asked(DOWNSTREAM_MILESTONE) && !asked(UPSTREAM_MILESTONE));
    }

    #[test]
    fn non_participants_send_no_milestone_requests_and_get_no_milestone_rows() {
        let (client, mock) = serve("某某", |path| match path {
            REFERRAL => Reply::Data(referral_with(json!({
                "is_upstream": false, "my_upstream": {"is_bound": false}, "downstream_count": 0
            }))),
            UPSTREAM_MILESTONE | DOWNSTREAM_MILESTONE => panic!("未參加不應查里程碑"),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        let labels: Vec<&str> = profile
            .friends
            .iter()
            .map(|(label, _)| label.as_str())
            .collect();
        assert_eq!(
            labels,
            [
                "本期活動",
                "大神身分",
                "小芽身分",
                "已邀請小芽",
                "我的返利",
                "攜友抽獎次數"
            ]
        );
        assert_eq!(mock.calls().len(), 4);
    }

    #[test]
    fn ended_period_shows_unclaimable_tiers_and_follows_the_settlement_deadline() {
        for (now, period, rebate) in [
            (
                1_800_000_001_u64,
                "本期已結束，返利結算中",
                "結算中，將於 2027-02-07 後陸續發放至遊戲內郵件",
            ),
            (
                1_802_000_000,
                "本期已結束",
                "已結算，已於 2027-02-07 後陸續發放至遊戲內郵件",
            ),
        ] {
            let (client, _) = serve("某某", move |path| match path {
                REFERRAL => Reply::Data(referral_with(json!({ "now": now }))),
                other => standard(other),
            });
            let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
            assert_eq!(find(&profile.friends, "本期活動"), Some(period));
            assert_eq!(find(&profile.friends, "返利結算"), Some(rebate));
            assert_eq!(
                find(&profile.friends, "大神待領獎勵"),
                Some("本期已結束，1 階未領取（官網標示為已結束）")
            );
        }
    }

    #[test]
    fn milestone_failure_is_reported_in_its_own_row() {
        let (client, _) = serve("某某", |path| match path {
            UPSTREAM_MILESTONE => Reply::Refuse(30020, "里程碑暫停"),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應保留");
        let friends = &profile.friends;
        assert_eq!(
            find(friends, "大神里程碑"),
            Some("未取得：網站拒絕（code=30020）：里程碑暫停")
        );
        assert_eq!(find(friends, "大神里程碑進度"), None);
        assert_eq!(find(friends, "大神待領獎勵"), None);
        assert_eq!(find(friends, "已邀請小芽"), Some("3 人"));
        assert_eq!(
            find(friends, "返利結算"),
            Some("實時累計中，2027-02-07 統一發放至遊戲內郵件")
        );
    }

    #[test]
    fn referral_home_must_belong_to_the_verified_role() {
        for (role, used) in [
            (json!("fake-role"), true),
            (json!(0), true),
            (json!("0"), true),
            (json!("opaque+roleKey=="), true),
            (json!(77), false),
        ] {
            let (client, mock) = serve("某某", move |path| match path {
                REFERRAL => Reply::Data(referral_with(json!({ "role_id": role.clone() }))),
                UPSTREAM_MILESTONE if !used => panic!("角色不符不應再查里程碑"),
                other => standard(other),
            });
            let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應保留");
            if used {
                assert!(find(&profile.friends, "大神里程碑進度").is_some());
            } else {
                assert_eq!(
                    profile.friends,
                    rows(&[("攜友查詢", "未採用：攜友首頁的角色與已驗證的登入身份不符")])
                );
                assert_eq!(mock.calls().len(), 4);
            }
        }
    }

    #[test]
    fn milestone_tier_defaults_follow_the_official_page() {
        let (client, _) = serve("某某", |path| match path {
            REFERRAL => Reply::Data(referral_with(json!({
                "is_upstream": false, "my_upstream": {"is_bound": true}
            }))),
            DOWNSTREAM_MILESTONE => Reply::Data(json!({"list": [
                {"milestone": 1, "claimable": 1},
                {"required_score": 100, "claimable": true, "claimed": 0},
                "略過"
            ]})),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應可讀取");
        assert_eq!(
            find(&profile.friends, "小芽里程碑進度"),
            Some("已領取 0 / 2 階")
        );
        assert_eq!(
            find(&profile.friends, "小芽待領獎勵"),
            Some("2 階可領取（加入隊伍、100 分）")
        );
    }

    #[test]
    fn referral_failure_reports_status_without_touching_the_rest() {
        let (client, _) = serve("某某", |path| match path {
            REFERRAL => Reply::Refuse(30010, "活動未開啟"),
            other => standard(other),
        });
        let profile = fetch(&client, &Session::for_test(Site::Vip)).expect("名片應保留");
        assert_eq!(
            profile.friends,
            rows(&[("攜友查詢", "未取得：網站拒絕（code=30010）：活動未開啟")])
        );
        assert_eq!(profile.claimable, Some(3));
        assert_eq!(profile.school.as_deref(), Some("神相"));
    }

    #[test]
    fn referral_period_compares_times_without_assuming_their_unit() {
        let period =
            |now: Option<u64>, start: Option<u64>, end: Option<u64>, settle: Option<u64>| {
                let mut home = json!({});
                for (key, value) in [
                    ("now", now),
                    ("start_time", start),
                    ("end_time", end),
                    ("settle_end_time", settle),
                ] {
                    if let Some(value) = value {
                        home[key] = json!(value);
                    }
                }
                referral_period(home.as_object().expect("物件"))
            };
        assert_eq!(
            period(Some(1500), Some(1000), Some(2000), Some(3000)).as_deref(),
            Some("進行中")
        );
        assert_eq!(
            period(Some(500), Some(1000), Some(2000), None).as_deref(),
            Some("尚未開始")
        );
        assert_eq!(
            period(Some(2500), Some(1000), Some(2000), Some(3000)).as_deref(),
            Some("本期已結束，返利結算中")
        );
        assert_eq!(
            period(Some(3500), Some(1000), Some(2000), Some(3000)).as_deref(),
            Some("本期已結束")
        );
        assert_eq!(
            period(Some(2500), None, Some(2000), None).as_deref(),
            Some("本期已結束")
        );
        assert_eq!(period(Some(1500), None, Some(2000), None), None);
        assert_eq!(period(None, Some(1000), Some(2000), None), None);
    }

    #[test]
    fn claim_time_is_taipei_time_and_zero_values_are_absent() {
        for (value, expected) in [
            (json!(1_765_000_000), Some("2025-12-06 13:46:40")),
            (json!(1_765_000_000_000_i64), Some("2025-12-06 13:46:40")),
            (json!("1765000000"), Some("2025-12-06 13:46:40")),
            (
                json!("2026-12-07T05:10:00+08:00"),
                Some("2026-12-07 05:10:00"),
            ),
            (json!("2026-12-06T21:10:00Z"), Some("2026-12-07 05:10:00")),
            (json!("2026/12/07 05:10"), Some("2026/12/07 05:10")),
            (json!(0), None),
            (json!("0"), None),
            (json!(-5), None),
            (json!(1.5), None),
            (json!("0001-01-01T00:00:00Z"), None),
            (json!(""), None),
            (json!(true), None),
        ] {
            assert_eq!(claim_time(Some(&value)).as_deref(), expected, "{value}");
        }
        assert_eq!(claim_time(None), None);
    }

    #[test]
    fn card_that_disagrees_with_verified_login_stops() {
        let (client, _) = serve("另一個角色", standard);
        let error = fetch(&client, &Session::for_test(Site::Vip)).expect_err("角色名稱不符應停止");
        assert!(
            matches!(error, Error::Stop(ref message) if message.contains("角色名稱")),
            "{error}"
        );
        let (client, _) = serve("某某", |path| match path {
            CARD => {
                let mut other = card();
                other["server_name"] = json!("別的伺服器");
                Reply::Data(other)
            }
            other => standard(other),
        });
        let error = fetch(&client, &Session::for_test(Site::Vip)).expect_err("伺服器不符應停止");
        assert!(
            matches!(error, Error::Stop(ref message) if message.contains("伺服器")),
            "{error}"
        );
    }

    #[test]
    fn other_sites_and_logged_out_cards_are_refused_like_other_core_calls() {
        let (client, mock) = serve("某某", standard);
        let mut official = Session::for_test(Site::Official);
        official.site = Site::Official.key().to_owned();
        assert!(matches!(fetch(&client, &official), Err(Error::Stop(_))));
        assert!(mock.calls().is_empty(), "不是會員中心的登入不送出任何請求");
        let (client, mock) = serve("某某", |path| match path {
            CARD => Reply::Refuse(20000, "用戶未登入"),
            other => standard(other),
        });
        assert!(matches!(
            fetch(&client, &Session::for_test(Site::Vip)),
            Err(Error::Rejected { .. })
        ));
        assert_eq!(mock.calls().len(), 2, "名片失敗後不再查選用端點");
    }

    #[test]
    fn avatar_must_be_https_on_the_official_cdn() {
        let accepted = [
            "https://easebar.com/a.png",
            "https://HMT.res.easebar.com/path/a.png?x=1",
            "https://comm.res.easebar.com/a/b.jpg#frag",
        ];
        for url in accepted {
            assert_eq!(avatar_url(Some(&json!(url))).as_deref(), Some(url), "{url}");
        }
        let rejected = [
            "http://comm.res.easebar.com/a.png",
            "//comm.res.easebar.com/a.png",
            "https://evil-easebar.com/a.png",
            "https://easebar.com.evil.example/a.png",
            "https://user:pw@comm.res.easebar.com/a.png",
            "https://comm.res.easebar.com:8443/a.png",
            "https://comm.res.easebar.com\\@evil.example/a.png",
            "https://comm.res.easebar.com/a b.png",
            "https://.easebar.com/a.png",
            "https://127.0.0.1/a.png",
            "javascript:alert(1)",
            "",
        ];
        for url in rejected {
            assert_eq!(avatar_url(Some(&json!(url))), None, "{url}");
        }
        assert_eq!(avatar_url(Some(&json!(7))), None);
        assert_eq!(avatar_url(None), None);
    }

    #[test]
    fn signature_drops_game_markup_like_the_official_card() {
        for (raw, expected) in [
            (
                "#cffffff所有江湖偶遇，都是宿命相逢#Color_Default",
                Some("所有江湖偶遇，都是宿命相逢"),
            ),
            ("#cff000080紅#cffffffff白#Color_Default", Some("紅白")),
            ("第一行\n第二行", Some("第一行 第二行")),
            ("#1 #", Some("#1 #")),
            ("#cffffff#Color_Default", None),
            ("   ", None),
        ] {
            assert_eq!(plain_sign(raw).as_deref(), expected, "{raw:?}");
        }
    }

    #[test]
    fn profile_round_trips_and_reads_older_caches() {
        let profile = MemberProfile {
            role_id: Some("100".to_owned()),
            details: vec![("會員等級".to_owned(), "1".to_owned())],
            claimable: Some(2),
            ..MemberProfile::default()
        };
        let json = serde_json::to_string(&profile).expect("序列化");
        assert_eq!(
            serde_json::from_str::<MemberProfile>(&json).expect("還原"),
            profile
        );
        let older: MemberProfile =
            serde_json::from_str(r#"{"role_name":"某某","details":[["a","b"]]}"#).expect("舊快取");
        assert_eq!(older.role_name.as_deref(), Some("某某"));
        assert_eq!(older.details, [("a".to_owned(), "b".to_owned())]);
        assert!(older.benefits.is_empty() && older.claimable.is_none());
    }
}
