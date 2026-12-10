//! 簽到與免費獎勵的查詢及領取。

use std::collections::HashSet;
use std::fmt;

use serde_json::{Map, Value, json};

use crate::api::id_text;
use crate::lottery;
use crate::{Client, Error, Result, Session, Site, Store, WindowState};

const MAX_ITEMS: usize = 32;
const EVENT_STATUS: &str = "/activity-status?location=hmt";
const TASK_LIST: &str = "/ccc-task/list";
const MILESTONE_LIST: &str = "/personal-milestone-list";

/// 只查詢，或實際簽到、領獎並投入每日抽獎。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 唯讀查詢。
    Query,
    /// 簽到、領獎與每日抽獎。
    Claim,
}

/// 要處理的站點。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// 所有已設定且開放中的站點。
    All,
    /// 單一站點。
    Only(Site),
}

/// 個別福利的狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ItemStatus {
    /// 尚未符合領取條件。
    Locked,
    /// 符合領取條件。
    Available,
    /// 查詢時已完成。
    Completed,
    /// 本次寫入並確認完成。
    Claimed,
    /// 活動或項目已結束。
    Ended,
}

impl fmt::Display for ItemStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Locked => "未達條件",
            Self::Available => "可領取",
            Self::Completed => "已完成",
            Self::Claimed => "本次完成",
            Self::Ended => "已結束",
        })
    }
}

/// 網站內的福利種類與識別值。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ItemKind {
    /// 官方今日簽到。
    CheckIn,
    /// VIP 禮包，識別值為 gift_type。
    VipGift(u64),
    /// VIP 登入里程碑，識別值為登入天數。
    VipMilestone(u64),
    /// 二週年活動任務，識別值為 task_id。
    AnniversaryTask(u64),
    /// 二週年個人里程碑，識別值為 milestone_id。
    AnniversaryMilestone(u64),
    /// 臨時活動的開放狀態。
    Event,
}

impl ItemKind {
    fn write(self) -> Result<(&'static str, Option<Value>)> {
        let (path, payload) = match self {
            Self::CheckIn => ("/checkin/do", None),
            Self::VipGift(id) => ("/activity/claim-gift-pack", Some(json!({"gift_type": id}))),
            Self::VipMilestone(id) => (
                "/activity/claim-milestone",
                Some(json!({"login_count": id})),
            ),
            Self::AnniversaryTask(id) => ("/ccc-task/receive", Some(json!({"task_id": id}))),
            Self::AnniversaryMilestone(id) => (
                "/personal-milestone-claim",
                Some(json!({"milestone_id": id})),
            ),
            Self::Event => return Err(Error::stop("不支援的獎勵種類，停止操作")),
        };
        Ok((path, payload))
    }
}

/// 單個福利在這次執行中的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ItemReport {
    /// 同站內穩定的項目識別。
    pub kind: ItemKind,
    /// 網站或工具提供的顯示名稱。
    pub label: String,
    /// 最新確認的福利狀態。
    pub status: ItemStatus,
}

/// 一個站點的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SiteReport {
    /// 福利所屬站點。
    pub site: Site,
    /// 依網站回應順序列出的項目。
    pub items: Vec<ItemReport>,
    /// 二週年抽獎結果，其他站點無此欄位。
    pub lottery: Option<lottery::Status>,
}

/// 一次執行的結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct RunReport {
    /// 依站點順序列出的結果。未設定而略過的臨時站不列入。
    pub sites: Vec<SiteReport>,
}

/// 核對 session 的帳號、角色、伺服器與活動，通過後回傳已驗證的共用帳號資訊。
pub(crate) fn verify_identity(
    client: &Client,
    site: Site,
    session: &Session,
) -> Result<Map<String, Value>> {
    let (aid, role, server) = session.identity();
    for (field, value) in [
        ("account_token", Some(session.account_token.as_str())),
        ("aid", aid),
        ("role_id", role),
        ("server_id", server),
    ] {
        if value.is_none_or(str::is_empty) {
            return Err(Error::NeedsBinding(format!(
                "{site} 缺少 {field}，請先完成綁定"
            )));
        }
    }
    let info = client.login_info(site, session)?;
    let extra = info
        .get("channelExtra")
        .and_then(Value::as_object)
        .ok_or_else(|| Error::stop(format!("{site} 身份資料格式改變，停止操作")))?;
    if id_text(info.get("aid")).as_deref() != aid
        || id_text(extra.get("roleId")).as_deref() != role
        || id_text(extra.get("serverId")).as_deref() != server
        || info.get("activityName").and_then(Value::as_str) != Some(site.activity())
    {
        return Err(Error::stop(format!(
            "{site} 帳號、角色、伺服器或活動不符，停止操作"
        )));
    }
    Ok(info)
}

fn rows<'a>(data: &'a Map<String, Value>, field: &str) -> Result<&'a [Value]> {
    data.get(field)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| Error::stop(format!("{field} 格式改變，停止操作")))
}

fn optional_flag(data: &Map<String, Value>, field: &str) -> Result<bool> {
    match data.get(field) {
        None => Ok(false),
        Some(value) => value
            .as_bool()
            .ok_or_else(|| Error::stop(format!("臨時活動 {field} 狀態未知，停止操作"))),
    }
}

#[derive(Clone, Copy)]
enum Reward {
    Gift,
    LoginMilestone,
    Task,
    PersonalMilestone,
}

impl Reward {
    fn parse(self, row: &Value, unlocked: bool) -> Result<ItemReport> {
        let (id_field, status_field, identify): (&str, &str, fn(u64) -> ItemKind) = match self {
            Self::Gift => ("gift_type", "status", ItemKind::VipGift),
            Self::LoginMilestone => ("login_count", "status", ItemKind::VipMilestone),
            Self::Task => ("task_id", "task_status", ItemKind::AnniversaryTask),
            Self::PersonalMilestone => (
                "milestone_id",
                "claim_status",
                ItemKind::AnniversaryMilestone,
            ),
        };
        let bad = || Error::stop(format!("{id_field} 或 {status_field} 未知，停止操作"));
        let row = row.as_object().ok_or_else(bad)?;
        let id = row
            .get(id_field)
            .and_then(Value::as_u64)
            .filter(|&id| id > 0)
            .ok_or_else(bad)?;
        if matches!(self, Self::Gift) && id > 4 {
            return Err(bad());
        }
        let status = match row.get(status_field).and_then(Value::as_u64) {
            Some(1) => ItemStatus::Locked,
            Some(2) => ItemStatus::Available,
            Some(3) => ItemStatus::Completed,
            Some(4) if matches!(self, Self::Gift) => ItemStatus::Available,
            Some(4) if matches!(self, Self::Task) => ItemStatus::Ended,
            _ => return Err(bad()),
        };
        let status = if matches!(self, Self::Task | Self::PersonalMilestone) {
            let locked = optional_flag(row, "locked")?;
            let ended = optional_flag(row, "ended")?;
            if ended && status != ItemStatus::Completed {
                ItemStatus::Ended
            } else if status == ItemStatus::Available && (!unlocked || locked) {
                ItemStatus::Locked
            } else {
                status
            }
        } else {
            status
        };
        let label = match self {
            Self::Gift => row
                .get("gift_name")
                .and_then(Value::as_str)
                .filter(|name| !name.is_empty())
                .map_or_else(|| format!("禮包 {id}"), str::to_owned),
            Self::LoginMilestone => format!("登入 {id} 天獎勵"),
            Self::Task => {
                anniversary_task_name(id).map_or_else(|| format!("活動任務 {id}"), str::to_owned)
            }
            Self::PersonalMilestone => format!("個人累積完成 {id} 項"),
        };
        Ok(ItemReport {
            kind: identify(id),
            label,
            status,
        })
    }
}

/// 二週年任務的官方名稱，來自活動設定表 `ccc-tasks` 的 task_name_zh_hant。
// ponytail: 2026-11-28 抄錄的固定表；官方新增任務時顯示「活動任務 <id>」，需再核對設定表。
fn anniversary_task_name(id: u64) -> Option<&'static str> {
    Some(match id {
        1001 => "查看今日爆料",
        1002 => "預約新賽年",
        1003 => "前往Discord並加入社群",
        1004 => "前往Facebook並點擊追蹤",
        1005 => "查看3位隊員的角色名片",
        1006 => "查看5位隊員的角色名片",
        2101 => "領取日課點100點獎勵一次",
        2102 => "領取日課點100點獎勵三次",
        2103 => "領取日課點100點獎勵五次",
        2104 => "領取日課點100點獎勵七次",
        2105 => "完成賽年導引－揚帆起",
        2106 => "完成賽年導引－乘風去",
        2107 => "完成賽年導引－逐浪行",
        2108 => "完成賽年導引－瀚海志",
        3101 => "與隊員完成一次燃心畫境",
        3102 => "與隊員完成五次共同探索",
        3103 => "與隊員完成一局逆水俠棋",
        3104 => "與隊員完成一次萌萌泥互動",
        3105 => "與隊員完成一次戰場或公平論武",
        3106 => "與隊員完成一次星夢樂園多人玩法",
        _ => return None,
    })
}

#[derive(Default)]
struct Rewards {
    items: Vec<ItemReport>,
    seen: HashSet<ItemKind>,
}

impl Rewards {
    fn add(&mut self, reward: Reward, rows: &[Value], unlocked: bool) -> Result<()> {
        // ponytail: 單站最多 32 項，只處理已知的免費獎勵。網站擴充時先核對契約。
        if rows.len() > MAX_ITEMS - self.items.len() {
            return Err(Error::stop("獎勵數量超出已支援範圍，停止操作"));
        }
        for row in rows {
            let item = reward.parse(row, unlocked)?;
            if !self.seen.insert(item.kind) {
                return Err(Error::stop(format!(
                    "獎勵項目重複（{}），停止操作",
                    item.label
                )));
            }
            self.items.push(item);
        }
        Ok(())
    }
}

fn event_item(status: ItemStatus) -> ItemReport {
    ItemReport {
        kind: ItemKind::Event,
        label: "活動開放狀態".to_owned(),
        status,
    }
}

fn anniversary_items(client: &Client, session: &Session) -> Result<Vec<ItemReport>> {
    let site = Site::Anniversary2026;
    let status = client.get(site, session, EVENT_STATUS)?;
    let phase = match status.get("phase").and_then(Value::as_u64) {
        Some(1) => return Ok(vec![event_item(ItemStatus::Locked)]),
        Some(5) => return Ok(vec![event_item(ItemStatus::Ended)]),
        Some(phase @ (2 | 3 | 4 | 6)) => phase,
        _ => return Err(Error::stop("臨時活動 phase 未知，停止操作")),
    };
    match status.get("role_bound").and_then(Value::as_bool) {
        Some(true) => {}
        Some(false) => {
            return Err(Error::NeedsBinding(
                "請先在二週年活動頁手動完成角色綁定".to_owned(),
            ));
        }
        None => return Err(Error::stop("臨時活動 role_bound 格式改變，停止操作")),
    }
    let tasks = client.get(site, session, TASK_LIST)?;
    let milestones = client.get(site, session, MILESTONE_LIST)?;
    let mut rewards = Rewards::default();
    for group in rows(&tasks, "task_groups")? {
        let bad_group = || Error::stop("臨時活動任務分組狀態未知");
        let group = group.as_object().ok_or_else(bad_group)?;
        let allowed = match group.get("tab_id").and_then(Value::as_u64) {
            Some(1) => matches!(phase, 2 | 3 | 6),
            Some(2 | 3) => matches!(phase, 3 | 4),
            _ => return Err(bad_group()),
        };
        let locked = optional_flag(group, "locked")?;
        let ended = optional_flag(group, "ended")?;
        rewards.add(
            Reward::Task,
            rows(group, "tasks")?,
            allowed && !locked && !ended,
        )?;
    }
    rewards.add(
        Reward::PersonalMilestone,
        rows(&milestones, "milestones")?,
        matches!(phase, 3 | 4),
    )?;
    Ok(rewards.items)
}

fn benefit_items(client: &Client, site: Site, session: &Session) -> Result<Vec<ItemReport>> {
    match site {
        Site::Anniversary2026 => anniversary_items(client, session),
        Site::Official => {
            let data = client.get(site, session, "/user/info")?;
            if id_text(data.get("role_id")) != session.role_id
                || id_text(data.get("server_id")) != session.server_id
            {
                return Err(Error::stop("簽到狀態的角色或伺服器不符，停止操作"));
            }
            let status = match data.get("signed_today").and_then(Value::as_bool) {
                Some(false) => ItemStatus::Available,
                Some(true) => ItemStatus::Completed,
                None => return Err(Error::stop("signed_today 格式改變，停止操作")),
            };
            Ok(vec![ItemReport {
                kind: ItemKind::CheckIn,
                label: "今日簽到".to_owned(),
                status,
            }])
        }
        Site::Vip => {
            let data = client.get(site, session, "/activity/home-page")?;
            let mut rewards = Rewards::default();
            rewards.add(Reward::Gift, rows(&data, "benefits")?, true)?;
            rewards.add(Reward::LoginMilestone, rows(&data, "milestones")?, true)?;
            Ok(rewards.items)
        }
    }
}

fn find_item(client: &Client, site: Site, session: &Session, kind: ItemKind) -> Result<ItemReport> {
    benefit_items(client, site, session)?
        .into_iter()
        .find(|item| item.kind == kind)
        .ok_or_else(|| Error::stop("獎勵項目已改變，停止操作"))
}

fn claim_item(
    client: &Client,
    site: Site,
    session: &Session,
    kind: ItemKind,
) -> Result<ItemReport> {
    let mut current = find_item(client, site, session, kind)?;
    if current.status != ItemStatus::Available {
        return Ok(current);
    }
    let (path, payload) = kind.write()?;
    post_once(client, site, session, path, payload.as_ref())?;
    let unconfirmed = || {
        Error::stop(format!(
            "{} 已送出但結果未確認；先查狀態，勿直接重送",
            current.label
        ))
    };
    if find_item(client, site, session, kind)
        .map_err(|_| unconfirmed())?
        .status
        != ItemStatus::Completed
    {
        return Err(unconfirmed());
    }
    current.status = ItemStatus::Claimed;
    Ok(current)
}

// 有效的非零 code 代表明確拒絕。缺少或格式錯誤的 code 無法確認寫入結果。
pub(crate) fn post_once(
    client: &Client,
    site: Site,
    session: &Session,
    path: &str,
    payload: Option<&Value>,
) -> Result<()> {
    match client.post(site, session, path, payload) {
        Err(Error::Rejected { code, .. }) if code.parse::<i64>().is_err() => Err(Error::stop(
            format!("POST {path} 回應格式改變，操作結果未確認；先查狀態，勿直接重送"),
        )),
        result => result.map(|_| ()),
    }
}

/// 依選擇的站點查詢或領取福利，所有預查通過後才允許寫入。
///
/// # Errors
///
/// 身份不符、格式改變、網站拒絕或寫入結果未確認時停止並回傳錯誤。
pub fn run(
    client: &Client,
    store: &Store,
    selection: Selection,
    mode: Mode,
    out: &mut dyn FnMut(&str),
) -> Result<RunReport> {
    run_with_tickets(client, store, selection, mode, lottery::MAX_TICKETS, out)
}

/// 同 [`run`]，但二週年每日抽獎投入 `tickets` 張（1～5）。
///
/// # Errors
///
/// 同 [`run`]；`tickets` 不在 1～5 時也會停止。
pub fn run_with_tickets(
    client: &Client,
    store: &Store,
    selection: Selection,
    mode: Mode,
    tickets: u64,
    out: &mut dyn FnMut(&str),
) -> Result<RunReport> {
    let sites: &[Site] = match &selection {
        Selection::All => &Site::ALL,
        Selection::Only(site) => std::slice::from_ref(site),
    };
    let now = client.now();
    let mut sessions = Vec::new();
    let mut report = RunReport::default();
    for &site in sites {
        let window = site.window_state(now);
        if window != WindowState::Active {
            out(&format!("  {}：尚未開始或已到期，跳過。", site.label()));
            let (item, lottery) = if window == WindowState::Expired {
                (ItemStatus::Ended, lottery::Status::Ended)
            } else {
                (ItemStatus::Locked, lottery::Status::NotStarted)
            };
            report.sites.push(SiteReport {
                site,
                items: vec![event_item(item)],
                lottery: Some(lottery),
            });
            continue;
        }
        let session = match store.get(site) {
            Some(session) => session,
            None if selection == Selection::All && site.is_temporary() => {
                out(&format!(
                    "  {site}：尚未設定，跳過臨時活動；可先 mint {site}。"
                ));
                continue;
            }
            None => {
                return Err(Error::NeedsBinding(format!(
                    "{site} 缺少有效 session，請先 capture 或 mint"
                )));
            }
        };
        sessions.push((site, session));
    }
    if let Some((_, first)) = sessions.first()
        && sessions
            .iter()
            .any(|(_, session)| session.identity() != first.identity())
    {
        return Err(Error::stop("同一份 store 的站點身份不同，請分開帳號資料"));
    }

    let mut prepared = Vec::with_capacity(sessions.len());
    for (site, session) in sessions {
        verify_identity(client, site, session)?;
        let items = benefit_items(client, site, session)?;
        let plan = (site == Site::Anniversary2026)
            .then(|| lottery::preflight(client, session, tickets))
            .transpose()?;
        prepared.push((site, session, items, plan));
    }

    let claim = mode == Mode::Claim;
    for (site, session, mut items, plan) in prepared {
        out(&format!(
            "== {}：{} ==",
            site.label(),
            if claim { "執行" } else { "只查詢" }
        ));
        for item in &mut items {
            if claim && item.status == ItemStatus::Available {
                *item = claim_item(client, site, session, item.kind)?;
                if item.status == ItemStatus::Claimed {
                    out(&format!("  已完成並確認：{}", item.label));
                }
            }
        }
        for item in &items {
            out(&format!("  {}：{}", item.label, item.status));
        }
        let lottery = plan
            .map(|plan| lottery::execute(client, session, mode, tickets, plan))
            .transpose()?;
        if let Some(status) = lottery {
            out(&format!("  每日抽獎：{status}"));
        }
        report.sites.push(SiteReport {
            site,
            items,
            lottery,
        });
    }
    report.sites.sort_by_key(|entry| entry.site);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

    use super::*;
    use crate::testing::{MockTransport, TestClock};
    use crate::{LOGIN_INFO_PATH, Method, Request};

    const NOON: &str = "2026-11-28T12:00:00+08:00";

    fn store(sites: &[Site]) -> Store {
        let mut store = Store::default();
        for &site in sites {
            store.insert(site, Session::for_test(site));
        }
        store
    }

    fn identity(site: Site) -> Value {
        json!({
            "aid": "fake-aid", "channelExtra": {"roleId": "fake-role", "serverId": "fake-server"},
            "activityName": site.activity()
        })
    }

    fn client(mock: MockTransport, now: &str) -> (Client, Arc<MockTransport>) {
        let mock = Arc::new(mock);
        (
            Client::new(mock.clone(), Arc::new(TestClock::at(now))),
            mock,
        )
    }

    fn posts(mock: &MockTransport) -> Vec<Request> {
        mock.calls()
            .into_iter()
            .filter(|req| req.method == Method::Post)
            .collect()
    }

    fn request_site(req: &Request) -> Site {
        Site::ALL
            .into_iter()
            .find(|site| {
                req.headers
                    .iter()
                    .any(|(key, value)| key == "Referer" && value == site.page())
            })
            .expect("測試請求應帶活動頁來源")
    }

    #[test]
    fn mixed_store_identity_stops_before_requests() {
        let mut store = store(&[Site::Vip, Site::Official]);
        let mut other = Session::for_test(Site::Official);
        other.role_id = Some("other-role".to_owned());
        store.insert(Site::Official, other);
        let (client, mock) = client(
            MockTransport::new(|req| panic!("不應送出請求：{}", req.url)),
            NOON,
        );
        let error = run(&client, &store, Selection::All, Mode::Claim, &mut |_| {})
            .expect_err("應拒絕混用角色");
        assert!(error.to_string().contains("身份不同"), "{error}");
        assert!(mock.calls().is_empty());
    }

    #[test]
    fn second_site_identity_or_sign_in_role_mismatch_prevents_first_site_post() {
        for field in [
            "aid",
            "roleId",
            "serverId",
            "activityName",
            "role_id",
            "server_id",
        ] {
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    assert_eq!(req.method, Method::Get);
                    let site = request_site(req);
                    let data = if req.url.ends_with(LOGIN_INFO_PATH) {
                        let mut data = identity(site);
                        if site == Site::Official {
                            match field {
                                "aid" | "activityName" => data[field] = json!("不相符"),
                                "roleId" | "serverId" => {
                                    data["channelExtra"][field] = json!("不相符")
                                }
                                _ => {}
                            }
                        }
                        data
                    } else if req.url.ends_with("/activity/home-page") {
                        json!({"benefits": [{"gift_type": 1, "status": 2}], "milestones": []})
                    } else if req.url.ends_with("/user/info") {
                        let mut data = json!({"role_id": "fake-role", "server_id": "fake-server", "signed_today": false});
                        data[field] = json!("不相符");
                        data
                    } else {
                        panic!("未預期的請求：{}", req.url)
                    };
                    MockTransport::ok_json(data)
                }),
                NOON,
            );
            let error = run(
                &client,
                &store(&[Site::Vip, Site::Official]),
                Selection::All,
                Mode::Claim,
                &mut |_| {},
            )
            .expect_err("身分不符應停止");
            assert!(error.to_string().contains("不符"), "{field}: {error}");
            assert!(posts(&mock).is_empty(), "{field}");
        }
    }

    #[test]
    fn official_checkin_posts_once_and_requires_confirmation() {
        for confirm in [true, false] {
            let sent = AtomicBool::new(false);
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    let data = if req.method == Method::Get && req.url.ends_with(LOGIN_INFO_PATH) {
                        identity(Site::Official)
                    } else if req.method == Method::Get && req.url.ends_with("/user/info") {
                        json!({"role_id": "fake-role", "server_id": "fake-server", "signed_today": confirm && sent.load(SeqCst)})
                    } else if req.method == Method::Post && req.url.ends_with("/checkin/do") {
                        assert!(req.body.is_none(), "簽到無 payload");
                        sent.store(true, SeqCst);
                        json!({})
                    } else {
                        panic!("未預期的請求：{}", req.url)
                    };
                    MockTransport::ok_json(data)
                }),
                NOON,
            );
            let mut lines = Vec::new();
            let result = run(
                &client,
                &store(&[Site::Official]),
                Selection::Only(Site::Official),
                Mode::Claim,
                &mut |line| lines.push(line.to_owned()),
            );
            assert_eq!(
                mock.calls()
                    .iter()
                    .map(|req| req.method)
                    .collect::<Vec<_>>(),
                [
                    Method::Get,
                    Method::Get,
                    Method::Get,
                    Method::Post,
                    Method::Get
                ]
            );
            if confirm {
                let report = result.expect("應確認簽到完成");
                assert_eq!(report.sites[0].items[0].status, ItemStatus::Claimed);
            } else {
                let error = result.expect_err("網站尚未確認簽到");
                assert!(error.to_string().contains("勿直接重送"), "{error}");
                assert!(!lines.iter().any(|line| line.contains("已完成並確認")));
            }
        }
    }

    fn body(req: &Request) -> Value {
        serde_json::from_str(req.body.as_deref().expect("寫入應有 JSON payload"))
            .expect("JSON payload 應可解析")
    }

    #[test]
    fn vip_claims_gift_difference_and_login_milestone_with_item_payloads() {
        let writes = AtomicUsize::new(0);
        let (client, mock) = client(
            MockTransport::new(move |req| {
                let data = match req.method {
                    Method::Get if req.url.ends_with(LOGIN_INFO_PATH) => identity(Site::Vip),
                    Method::Get if req.url.ends_with("/activity/home-page") => {
                        let count = writes.load(SeqCst);
                        json!({
                            "benefits": [{"gift_type": 2, "gift_name": "每週禮包", "status": if count > 0 {3} else {4}}, {"gift_type": 3, "status": 1}],
                            "milestones": [{"login_count": 7, "status": if count > 1 {3} else {2}}]
                        })
                    }
                    Method::Post if req.url.ends_with("/activity/claim-gift-pack") => {
                        assert_eq!(body(req), json!({"gift_type": 2}));
                        assert_eq!(writes.fetch_add(1, SeqCst), 0);
                        json!({})
                    }
                    Method::Post if req.url.ends_with("/activity/claim-milestone") => {
                        assert_eq!(body(req), json!({"login_count": 7}));
                        assert_eq!(writes.fetch_add(1, SeqCst), 1);
                        json!({})
                    }
                    _ => panic!("未預期的請求：{}", req.url),
                };
                MockTransport::ok_json(data)
            }),
            NOON,
        );
        let report = run(
            &client,
            &store(&[Site::Vip]),
            Selection::Only(Site::Vip),
            Mode::Claim,
            &mut |_| {},
        )
        .expect("應確認 VIP 福利");
        let items = &report.sites[0].items;
        assert_eq!(items[0].label, "每週禮包");
        assert_eq!(
            items
                .iter()
                .map(|item| (item.kind, item.status))
                .collect::<Vec<_>>(),
            [
                (ItemKind::VipGift(2), ItemStatus::Claimed),
                (ItemKind::VipGift(3), ItemStatus::Locked),
                (ItemKind::VipMilestone(7), ItemStatus::Claimed)
            ]
        );
        assert_eq!(posts(&mock).len(), 2);
    }

    #[test]
    fn anniversary_phase_tab_and_lock_flags_control_claim_eligibility() {
        use ItemStatus::{Available, Completed, Ended, Locked};
        for (phase, expected) in [
            (1, vec![Locked]),
            (2, vec![Available, Locked, Locked, Completed, Ended, Locked]),
            (
                3,
                vec![Available, Available, Locked, Completed, Ended, Available],
            ),
            (
                4,
                vec![Locked, Available, Locked, Completed, Ended, Available],
            ),
            (5, vec![Ended]),
            (6, vec![Available, Locked, Locked, Completed, Ended, Locked]),
        ] {
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    assert_eq!(req.method, Method::Get);
                    let data = if req.url.ends_with(LOGIN_INFO_PATH) {
                        identity(Site::Anniversary2026)
                    } else if req.url.ends_with(EVENT_STATUS) {
                        json!({"phase": phase, "role_bound": true})
                    } else if req.url.ends_with(TASK_LIST) {
                        json!({"task_groups": [
                            {"tab_id": 1, "tasks": [{"task_id": 1, "task_status": 2}]},
                            {"tab_id": 2, "tasks": [{"task_id": 2, "task_status": 2}]},
                            {"tab_id": 3, "locked": true, "tasks": [
                                {"task_id": 3, "task_status": 2},
                                {"task_id": 4, "task_status": 3, "ended": true},
                                {"task_id": 5, "task_status": 2, "ended": true}
                            ]}
                        ]})
                    } else if req.url.ends_with(MILESTONE_LIST) {
                        json!({"milestones": [{"milestone_id": 1, "claim_status": 2}]})
                    } else {
                        panic!("未預期的請求：{}", req.url)
                    };
                    MockTransport::ok_json(data)
                }),
                "2026-11-07T12:00:00+08:00",
            );
            let report = run(
                &client,
                &store(&[Site::Anniversary2026]),
                Selection::Only(Site::Anniversary2026),
                Mode::Query,
                &mut |_| {},
            )
            .expect("應顯示活動階段允許的項目");
            assert_eq!(
                report.sites[0]
                    .items
                    .iter()
                    .map(|item| item.status)
                    .collect::<Vec<_>>(),
                expected,
                "phase {phase}"
            );
            if matches!(phase, 1 | 5) {
                assert_eq!(mock.calls().len(), 2, "phase {phase}");
            }
        }
    }

    #[test]
    fn expired_temporary_site_sends_no_requests() {
        let (client, mock) = client(
            MockTransport::new(|req| panic!("過期後不應送出請求：{}", req.url)),
            "2027-01-16T00:00:00+08:00",
        );
        let report = run(
            &client,
            &store(&[Site::Anniversary2026]),
            Selection::Only(Site::Anniversary2026),
            Mode::Claim,
            &mut |_| {},
        )
        .expect("過期站點應略過");
        assert_eq!(report.sites[0].items[0].status, ItemStatus::Ended);
        assert_eq!(report.sites[0].lottery, Some(lottery::Status::Ended));
        assert!(mock.calls().is_empty());
    }

    #[test]
    fn all_skips_unconfigured_temporary_site() {
        let (client, mock) = client(
            MockTransport::new(|req| {
                assert_eq!(req.method, Method::Get);
                let site = request_site(req);
                assert_ne!(site, Site::Anniversary2026);
                let data = if req.url.ends_with(LOGIN_INFO_PATH) {
                    identity(site)
                } else if req.url.ends_with("/activity/home-page") {
                    json!({"benefits": [], "milestones": []})
                } else if req.url.ends_with("/user/info") {
                    json!({"role_id": "fake-role", "server_id": "fake-server", "signed_today": true})
                } else {
                    panic!("未預期的請求：{}", req.url)
                };
                MockTransport::ok_json(data)
            }),
            NOON,
        );
        let mut lines = Vec::new();
        let report = run(
            &client,
            &store(&[Site::Vip, Site::Official]),
            Selection::All,
            Mode::Claim,
            &mut |line| lines.push(line.to_owned()),
        )
        .expect("常設站可完成");
        assert_eq!(
            report
                .sites
                .iter()
                .map(|site| site.site)
                .collect::<Vec<_>>(),
            [Site::Vip, Site::Official]
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("尚未設定，跳過臨時活動"))
        );
        assert_eq!(mock.calls().len(), 4);
    }

    #[test]
    fn rewards_are_claimed_before_lottery_recheck_and_invalid_preflight_blocks_all_writes() {
        for failure in [None, Some("reward"), Some("lottery")] {
            let stage = AtomicUsize::new(0);
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    let current = stage.load(SeqCst);
                    let data = match req.method {
                        Method::Get if req.url.ends_with(LOGIN_INFO_PATH) => {
                            identity(request_site(req))
                        }
                        Method::Get if req.url.ends_with("/activity/home-page") => {
                            json!({"benefits": [{"gift_type": 1, "status": if current > 0 {3} else {2}}], "milestones": []})
                        }
                        Method::Get if req.url.ends_with("/user/info") => {
                            json!({"role_id": "fake-role", "server_id": "fake-server", "signed_today": true})
                        }
                        Method::Get if req.url.ends_with(EVENT_STATUS) => {
                            json!({"phase": 3, "role_bound": true})
                        }
                        Method::Get if req.url.ends_with(TASK_LIST) => json!({"task_groups": [
                            {"tab_id": 1, "tasks": [{"task_id": 101, "task_status": if failure == Some("reward") {99} else if current >= 2 {3} else {2}}]}
                        ]}),
                        Method::Get if req.url.ends_with(MILESTONE_LIST) => {
                            json!({"milestones": []})
                        }
                        Method::Get if req.url.ends_with("/ccc-lottery/get/status") => json!({
                            "bet_id": if current == 3 {42} else {0}, "ticket_count": if current == 3 {5} else {0},
                            "score": if current >= 2 {7} else {4},
                            "button_status": if failure == Some("lottery") {99} else if current == 3 {3} else {2},
                            "can_bet": current != 3, "phone_bound": true, "max_tickets": 5,
                            "display_date": "2026-11-28", "bet_day": "20261128",
                            "server_time": "2026-11-28T12:00:00.123456789+08:00", "bet_deadline": "2026-11-28T16:00:00+08:00"
                        }),
                        Method::Post if req.url.ends_with("/activity/claim-gift-pack") => {
                            assert_eq!(stage.fetch_add(1, SeqCst), 0);
                            json!({})
                        }
                        Method::Post if req.url.ends_with("/ccc-task/receive") => {
                            assert_eq!(body(req), json!({"task_id": 101}));
                            assert_eq!(stage.fetch_add(1, SeqCst), 1);
                            json!({})
                        }
                        Method::Post if req.url.ends_with("/ccc-lottery/bet/submit") => {
                            assert_eq!(
                                body(req),
                                json!({"bet_day": "20261128", "ticket_count": 5})
                            );
                            assert_eq!(stage.fetch_add(1, SeqCst), 2);
                            json!({})
                        }
                        _ => panic!("未預期的請求：{}", req.url),
                    };
                    MockTransport::ok_json(data)
                }),
                NOON,
            );
            let result = run(
                &client,
                &store(&Site::ALL),
                Selection::All,
                Mode::Claim,
                &mut |_| {},
            );
            if let Some(failure) = failure {
                assert!(result.is_err(), "{failure}");
                assert!(posts(&mock).is_empty(), "{failure}");
            } else {
                let result = result.expect("領獎增加餘額後應完成投入");
                assert_eq!(result.sites[2].items[0].status, ItemStatus::Claimed);
                assert_eq!(
                    result.sites[2].lottery,
                    Some(lottery::Status::Confirmed { tickets: 5 })
                );
                let calls = mock.calls();
                let sequence = calls
                    .iter()
                    .filter(|req| req.method == Method::Post || req.url.contains("/ccc-lottery/"))
                    .map(|req| req.url.rsplit('/').next().expect("請求應有路徑"))
                    .collect::<Vec<_>>();
                assert_eq!(
                    sequence,
                    [
                        "status",
                        "claim-gift-pack",
                        "receive",
                        "status",
                        "submit",
                        "status"
                    ]
                );
            }
        }
    }

    #[test]
    fn oversize_or_duplicate_vip_snapshot_stops_before_post() {
        for milestones in [
            vec![json!({"login_count": 1, "status": 2}); 2],
            (1..=33)
                .map(|day| json!({"login_count": day, "status": 2}))
                .collect(),
        ] {
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    assert_eq!(req.method, Method::Get);
                    let data = if req.url.ends_with(LOGIN_INFO_PATH) {
                        identity(Site::Vip)
                    } else {
                        assert!(req.url.ends_with("/activity/home-page"));
                        json!({"benefits": [], "milestones": milestones})
                    };
                    MockTransport::ok_json(data)
                }),
                NOON,
            );
            assert!(
                run(
                    &client,
                    &store(&[Site::Vip]),
                    Selection::Only(Site::Vip),
                    Mode::Claim,
                    &mut |_| {}
                )
                .is_err()
            );
            assert_eq!(mock.calls().len(), 2);
        }
    }
}
