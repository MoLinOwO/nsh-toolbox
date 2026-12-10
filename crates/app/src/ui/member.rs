//! 總覽頁的會員名片與新手引導。
//!
//! 縮圖顯示角色身分（伺服器、幫會、UID）、福利與攜友摘要。展開後依角色資料、會員福利、
//! 攜友活動與登入狀態分組，名片上方已顯示的欄位不再重複；官網的禮包說明拆成狀態與說明，
//! 登入里程碑合併成一列。匯出 SVG 使用同一份整理後的內容。頭像一律使用本機快取的圖片，
//! 介面不會自己連線載入頭像網址。
use super::{Dashboard, banner, button, chip, pressable, tone};
use crate::{
    card_export::{self, Format},
    runtime::{Action, Model},
    schedule::Job,
    summary::Tone,
    theme::{Accent, Palette},
};
use chrono::{DateTime, FixedOffset};
use gpui_kit::{
    App, ClickEvent, ClipboardItem, Context, Div, FontWeight, Image, ObjectFit, Role, SharedString,
    Stateful, Toggled, Window, div, img, prelude::*, px,
};
use nsh_benefits_core::{Site, WindowState, lottery::MAX_TICKETS, member::MemberProfile, taipei};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// 縮圖上每個摘要預覽的項目數。
const PREVIEW: usize = 3;
/// 展開檢視每個清單最多列出的項目數，避免異常資料讓畫面失控。
const LIST_LIMIT: usize = 200;
/// 匯出時每個清單最多列出的項目數（與核心名片明細的列數上限相同）。
const EXPORT_LIMIT: usize = 64;
/// 明細名稱後面標示資料來源的字樣，畫面上不需要。
const LOGIN_SOURCE: &str = "（登入資料）";
/// 不列出的明細：職業編號只是流派的代碼，流派已顯示在名片上方。
const HIDDEN_DETAILS: [&str; 1] = ["職業編號"];

/// 匯出名片時可以勾選的內容；伺服器、幫會、UID、流派與會員稱號一律匯出。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Avatar,
    Signature,
    Details,
    Benefits,
    Friends,
}

impl Part {
    const ALL: [Self; 5] = [
        Self::Avatar,
        Self::Signature,
        Self::Details,
        Self::Benefits,
        Self::Friends,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Avatar => "export-avatar",
            Self::Signature => "export-signature",
            Self::Details => "export-details",
            Self::Benefits => "export-benefits",
            Self::Friends => "export-friends",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Avatar => "頭像",
            Self::Signature => "簽名",
            Self::Details => "角色資料",
            Self::Benefits => "會員福利",
            Self::Friends => "攜友活動",
        }
    }
}

#[derive(Clone, Copy)]
struct Options {
    avatar: bool,
    signature: bool,
    details: bool,
    benefits: bool,
    friends: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            avatar: true,
            signature: true,
            details: true,
            benefits: true,
            friends: true,
        }
    }
}

impl Options {
    fn on(self, part: Part) -> bool {
        match part {
            Part::Avatar => self.avatar,
            Part::Signature => self.signature,
            Part::Details => self.details,
            Part::Benefits => self.benefits,
            Part::Friends => self.friends,
        }
    }

    fn flip(&mut self, part: Part) {
        let flag = match part {
            Part::Avatar => &mut self.avatar,
            Part::Signature => &mut self.signature,
            Part::Details => &mut self.details,
            Part::Benefits => &mut self.benefits,
            Part::Friends => &mut self.friends,
        };
        *flag = !*flag;
    }
}

/// 名片匯出的勾選項目與進度。
#[derive(Default)]
pub(super) struct Export {
    options: Options,
    format: Format,
    /// 存檔視窗開啟中或正在寫檔；期間不接受再次匯出。
    busy: bool,
    /// 上次存檔的資料夾，下次從這裡開始選。
    dir: Option<PathBuf>,
    /// 最近一次匯出的結果：成功時是檔案路徑，失敗時是原因。
    note: Option<Result<PathBuf, String>>,
}

/// 名片目前要顯示與匯出的內容，欄位都借用自 [Model]。
struct Card<'a> {
    name: &'a str,
    uid: Option<&'a str>,
    server: Option<&'a str>,
    school: Option<&'a str>,
    guild: Option<&'a str>,
    title: Option<&'a str>,
    signature: Option<&'a str>,
    claimable: Option<u64>,
    details: &'a [(String, String)],
    benefits: &'a [(String, String)],
    friends: &'a [(String, String)],
}

fn text(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// 名片必須屬於目前綁定的角色：UID 不同就當成過期資料，不顯示也不匯出。
fn same_role(m: &Model, profile: &MemberProfile) -> bool {
    match (text(&profile.role_id), m.account.uid.as_deref()) {
        (Some(id), Some(uid)) => id == uid,
        (Some(_), None) => false,
        (None, _) => true,
    }
}

/// 目前要顯示的名片；還沒有名片、或名片屬於別的角色時為 None。
fn current(m: &Model) -> Option<Card<'_>> {
    let p = m.profile.as_ref()?;
    if !same_role(m, p) {
        return None;
    }
    Some(Card {
        name: text(&p.role_name)
            .or(m.account.role.as_deref())
            .unwrap_or("未命名角色"),
        uid: text(&p.role_id).or(m.account.uid.as_deref()),
        server: text(&p.server_name).or(m.account.server.as_deref()),
        school: text(&p.school),
        guild: text(&p.guild),
        title: text(&p.vip_title),
        signature: text(&p.signature),
        claimable: p.claimable,
        details: &p.details,
        benefits: &p.benefits,
        friends: &p.friends,
    })
}

/// 名片的流派名稱對應到內建或主題包的流派；比對方式與 Model::effective_accent 相同。
fn accent_of(school: &str) -> Option<Accent> {
    Accent::all().find(|accent| accent.label() == school.trim())
}

/// 一項會員福利：名稱、領取狀態與其餘說明（獎勵、解鎖等級、上次領取、下一級）。
#[derive(Debug, PartialEq, Eq)]
struct Benefit {
    label: String,
    status: Option<String>,
    notes: Vec<String>,
}

impl Benefit {
    /// 核心把福利寫成「名稱：內容」並以分號相連。「類型」與福利名稱相同時省略，
    /// 不是這種格式的內容整段當作說明。
    fn parse(label: &str, value: &str) -> Self {
        let mut status = None;
        let mut notes = Vec::new();
        for part in value.split('；').filter(|part| !part.is_empty()) {
            match part.split_once('：') {
                Some(("狀態", state)) => status = Some(state.to_owned()),
                Some(("類型", kind)) if kind == label => {}
                _ => notes.push(part.to_owned()),
            }
        }
        Self {
            label: label.to_owned(),
            status,
            notes,
        }
    }

    /// 匯出圖片用的單行文字：狀態在前，說明在後，省略領取時間。
    fn line(&self) -> String {
        self.status
            .iter()
            .chain(
                self.notes
                    .iter()
                    .filter(|note| !note.starts_with("上次領取")),
            )
            .cloned()
            .collect::<Vec<_>>()
            .join("；")
    }

    /// 摘要只放狀態；沒有狀態時用第一項說明。
    fn brief(&self) -> String {
        self.status
            .clone()
            .or_else(|| self.notes.first().cloned())
            .unwrap_or_default()
    }

    fn reward(&self) -> Option<&str> {
        self.notes
            .iter()
            .find_map(|note| note.strip_prefix("獎勵："))
    }
}

/// 「登入 N 天獎勵」的天數。
fn login_days(label: &str) -> Option<u64> {
    label
        .strip_prefix("登入 ")?
        .strip_suffix(" 天獎勵")?
        .parse()
        .ok()
}

/// 登入里程碑合併成一列：已領數量、可領的天數與下一個獎勵。
fn milestone_summary(items: &[(u64, Benefit)]) -> Benefit {
    let describe = |days: u64, item: &Benefit| match item.reward() {
        Some(reward) => format!("{days} 天（{reward}）"),
        None => format!("{days} 天"),
    };
    let with = |state: &'static str| {
        items
            .iter()
            .filter(move |(_, item)| item.status.as_deref() == Some(state))
    };
    let claimed = with("已領取").count();
    let ready: Vec<String> = with("可領取")
        .map(|(days, item)| describe(*days, item))
        .collect();
    let mut notes = Vec::new();
    if !ready.is_empty() {
        notes.push(format!("可領取：{}", ready.join("、")));
    }
    if let Some((days, item)) = with("未解鎖").next() {
        notes.push(format!("下一個：{}", describe(*days, item)));
    }
    Benefit {
        label: "登入獎勵".to_owned(),
        status: Some(if ready.is_empty() {
            format!("已領 {claimed} / {}", items.len())
        } else {
            "可領取".to_owned()
        }),
        notes,
    }
}

/// 福利狀態的顏色：可領取提醒、已領取完成，其他中性。
fn status_tone(status: &str) -> Tone {
    if status.starts_with('可') {
        Tone::Warn
    } else if status == "已領取" {
        Tone::Good
    } else {
        Tone::Neutral
    }
}

impl Card<'_> {
    fn detail(&self, label: &str) -> Option<&str> {
        self.details
            .iter()
            .find(|(name, _)| name == label)
            .map(|(_, value)| value.as_str())
    }

    /// 角色資料：不重複名片上方的幫會與 UID，會員等級併入下一級，累計登入加上單位，
    /// 段位去掉官網內部的等級數字。
    fn role_rows(&self) -> Vec<(String, String)> {
        let level = self.detail("會員等級");
        let next = self.detail("下一會員等級");
        self.details
            .iter()
            .filter_map(|(label, value)| {
                let label = label.strip_suffix(LOGIN_SOURCE).unwrap_or(label);
                let shown = [self.uid, self.guild].contains(&Some(value.as_str()));
                if shown
                    || HIDDEN_DETAILS.contains(&label)
                    || (label == "下一會員等級" && level.is_some())
                {
                    return None;
                }
                let (label, value) = match label {
                    "會員等級" => (
                        label,
                        match next {
                            Some(next) => format!("{value} 級，下一級：{next}"),
                            None => format!("{value} 級"),
                        },
                    ),
                    "累計登入天數" => ("累計登入", format!("{value} 天")),
                    _ if label.starts_with("段位") => (
                        label,
                        value
                            .split_once('（')
                            .filter(|(_, rest)| {
                                rest.starts_with("等級") || rest.starts_with("子等級")
                            })
                            .map_or(value.as_str(), |(name, _)| name)
                            .to_owned(),
                    ),
                    _ => (label, value.clone()),
                };
                Some((label.to_owned(), value))
            })
            .collect()
    }

    /// 會員福利：禮包拆成狀態與說明，登入里程碑合併成一列。角色資料已有累計登入天數時，
    /// 不再列出相同的里程碑進度。
    fn benefit_rows(&self) -> Vec<Benefit> {
        let counted = self.detail("累計登入天數").is_some();
        let mut rows = Vec::new();
        let mut milestones = Vec::new();
        for (label, value) in self.benefits {
            if counted && label == "登入里程碑進度" {
                continue;
            }
            let item = Benefit::parse(label, value);
            match login_days(label) {
                Some(days) => milestones.push((days, item)),
                None => rows.push(item),
            }
        }
        if !milestones.is_empty() {
            rows.push(milestone_summary(&milestones));
        }
        rows
    }

    /// 匯出圖片的內容：角色身分一定放入，其餘依勾選；配色與人物圖取自角色流派。
    fn sheet(
        &self,
        options: Options,
        avatar: Option<&Arc<Image>>,
        fallback: Accent,
        date: String,
    ) -> card_export::Sheet {
        let school_accent = self.school.and_then(accent_of);
        let accent = school_accent.unwrap_or(fallback);
        let mut stats = Vec::new();
        let mut ranks = Vec::new();
        let mut details = Vec::new();
        if options.details {
            for (label, value) in self.role_rows() {
                let rank = label
                    .strip_prefix("段位")
                    .map(|play| play.trim_start_matches('・'))
                    .filter(|_| value.chars().count() <= 12);
                match (label.as_str(), rank) {
                    ("會員等級", _) => {
                        let (level, next) = value
                            .split_once("，下一級：")
                            .map_or((value.as_str(), None), |(level, next)| (level, Some(next)));
                        stats.push((label.clone(), level.to_owned()));
                        if let Some(next) = next {
                            details.push(("下一會員等級".to_owned(), next.to_owned()));
                        }
                    }
                    ("角色等級" | "累計登入" | "賽季", _) => stats.push((label, value)),
                    (_, Some("")) => ranks.push(("段位".to_owned(), value)),
                    (_, Some(play)) => ranks.push((play.to_owned(), value)),
                    _ => details.push((label, value)),
                }
            }
            // 數值方塊固定以角色等級開頭。
            stats.sort_by_key(|(label, _)| {
                ["角色等級", "會員等級", "累計登入", "賽季"]
                    .iter()
                    .position(|name| name == label)
            });
        }
        let mut sections = Vec::new();
        if options.benefits {
            let rows = self
                .benefit_rows()
                .into_iter()
                .take(EXPORT_LIMIT)
                .map(|item| {
                    let line = item.line();
                    (item.label, line)
                })
                .collect();
            sections.push(("會員福利".to_owned(), rows));
        }
        if options.friends {
            let rows = self.friends.iter().take(EXPORT_LIMIT).cloned().collect();
            sections.push(("攜友活動".to_owned(), rows));
        }
        let tones = accent.tones();
        card_export::Sheet {
            name: self.name.to_owned(),
            school: self.school.map(str::to_owned),
            title: self.title.map(str::to_owned),
            identity: [
                ("伺服器", self.server),
                ("幫會", self.guild),
                ("UID", self.uid),
            ]
            .into_iter()
            .filter_map(|(label, value)| Some((label.to_owned(), value?.to_owned())))
            .collect(),
            signature: self
                .signature
                .filter(|_| options.signature)
                .map(str::to_owned),
            stats,
            ranks,
            details,
            sections,
            avatar: avatar
                .filter(|_| options.avatar)
                .map(|image| image.bytes.clone()),
            art: accent.art().map(|image| image.bytes.clone()),
            icon: school_accent.map(|accent| accent.icon().bytes.clone()),
            accent: tones.dark,
            secondary: tones.secondary,
            date,
        }
    }
}

/// 存檔視窗預設的檔名：角色名稱去掉不能用在檔名的字元，再加上格式的副檔名。
fn file_name(name: &str, extension: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c))
        .take(40)
        .collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if clean.is_empty() {
        format!("角色名片.{extension}")
    } else {
        format!("{clean}-角色名片.{extension}")
    }
}

/// 存檔視窗不限副檔名；副檔名不符就補上，並回報有沒有改檔名（改過的檔名系統沒有確認過覆寫）。
fn with_extension(path: PathBuf, extension: &str) -> (PathBuf, bool) {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
    {
        return (path, false);
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(extension);
    (PathBuf::from(name), true)
}

/// 存檔視窗第一次開啟的資料夾：使用者資料夾；找不到時交給系統決定。
fn home() -> PathBuf {
    #[cfg(windows)]
    let key = "USERPROFILE";
    #[cfg(not(windows))]
    let key = "HOME";
    std::env::var_os(key).map(PathBuf::from).unwrap_or_default()
}

/// 名片更新時間與距今多久。
fn updated_at(updated: DateTime<FixedOffset>) -> String {
    let seconds = (chrono::Utc::now() - updated.with_timezone(&chrono::Utc)).num_seconds();
    let ago = match seconds {
        ..60 => "剛剛".to_owned(),
        60..3600 => format!("{} 分鐘前", seconds / 60),
        3600..86400 => format!("{} 小時前", seconds / 3600),
        _ => format!("{} 天前", seconds / 86400),
    };
    format!(
        "{}（{ago}）",
        updated.with_timezone(&taipei()).format("%m-%d %H:%M")
    )
}

/// 文字旁邊的小按鈕（複製、在資料夾中顯示）。
fn mini(
    p: &Palette,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let label = label.into();
    let focus = p.text;
    div()
        .id(id.clone())
        .role(Role::Button)
        .aria_label(label.clone())
        .accessibility_id(id)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .px_2()
        .py_0p5()
        .rounded_md()
        .text_xs()
        .bg(p.accent_soft)
        .text_color(p.accent)
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .hover(|s| s.opacity(0.8))
        .focus(move |s| s.border_color(focus))
        .on_click(on_click)
        .child(label)
}

/// 圓形頭像。只顯示本機快取的圖片；沒有時改用流派圖示，不會連線載入網址。
fn avatar(p: &Palette, image: Option<&Arc<Image>>, fallback: Accent, size: f32) -> Div {
    let frame = div()
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border_2()
        .border_color(p.accent)
        .bg(p.accent_soft);
    match image {
        Some(image) => frame.child(
            img(image.clone())
                .size_full()
                .rounded_full()
                .object_fit(ObjectFit::Cover)
                .aria_label("角色頭像"),
        ),
        None => frame.child(
            img(fallback.icon())
                .size(px(size * 0.56))
                .aria_label("流派圖示"),
        ),
    }
}

fn school_chip(p: &Palette, label: &str, accent: Option<Accent>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .text_xs()
        .bg(p.neutral_soft)
        .children(accent.map(|accent| img(accent.icon()).size(px(14.))))
        .child(label.to_owned())
}

fn claimable_chip(p: &Palette, n: u64) -> Div {
    if n > 0 {
        let (fg, bg) = tone(p, Tone::Warn);
        chip(format!("可領取 {n} 項"), fg, bg)
    } else {
        let (fg, bg) = tone(p, Tone::Neutral);
        chip("沒有可領取項目", fg, bg)
    }
}

/// 縮圖上的摘要區塊：標題、筆數與前幾項。
fn summary(
    p: &Palette,
    title: &'static str,
    items: &[(String, String)],
    badge: Option<Div>,
) -> Div {
    div()
        .flex_1()
        .min_w(px(200.))
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded_lg()
        .bg(p.neutral_soft)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(title))
                .children(badge),
        )
        .when(items.is_empty(), |d| {
            d.child(div().text_xs().text_color(p.muted).child("沒有資料"))
        })
        .children(items.iter().take(PREVIEW).map(|(name, value)| {
            div()
                .flex()
                .gap_2()
                .text_xs()
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(p.muted)
                        .child(name.clone()),
                )
                .child(div().min_w_0().truncate().child(value.clone()))
        }))
        .when(items.len() > PREVIEW, |d| {
            d.child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("…另有 {} 項", items.len() - PREVIEW)),
            )
        })
}

fn summaries(p: &Palette, card: &Card<'_>) -> Div {
    let benefits: Vec<_> = card
        .benefit_rows()
        .into_iter()
        .map(|item| {
            let brief = item.brief();
            (item.label, brief)
        })
        .collect();
    div()
        .flex()
        .flex_wrap()
        .gap_3()
        .child(summary(
            p,
            "會員福利",
            &benefits,
            card.claimable.map(|n| claimable_chip(p, n)),
        ))
        .child(summary(p, "攜友活動", card.friends, None))
}

fn heading(title: &'static str) -> Div {
    div()
        .pb_1()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title)
}

/// 展開檢視的一列：名稱在左、內容在右，窄視窗時內容換到下一行。
fn field(p: &Palette, label: impl Into<SharedString>, value: Div) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_2()
        .py_1p5()
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .w(px(104.))
                .flex_shrink_0()
                .text_sm()
                .text_color(p.muted)
                .child(label.into()),
        )
        .child(div().flex_1().min_w(px(160.)).text_sm().child(value))
}

fn empty(p: &Palette) -> Div {
    div().py_1().text_sm().text_color(p.muted).child("沒有資料")
}

fn more(p: &Palette, len: usize) -> Option<Div> {
    (len > LIST_LIMIT).then(|| {
        div()
            .py_1()
            .text_sm()
            .text_color(p.muted)
            .child(format!("…另有 {} 項", len - LIST_LIMIT))
    })
}

/// 展開檢視的一組資料：標題，每項一列。
fn section(p: &Palette, title: &'static str, rows: &[(String, String)]) -> Div {
    div()
        .flex()
        .flex_col()
        .child(heading(title))
        .when(rows.is_empty(), |d| d.child(empty(p)))
        .children(
            rows.iter()
                .take(LIST_LIMIT)
                .map(|(label, value)| field(p, label.clone(), div().child(value.clone()))),
        )
        .children(more(p, rows.len()))
}

/// 會員福利：狀態以標籤顯示，獎勵、下一級等說明列在下方。
fn benefit_section(p: &Palette, items: &[Benefit]) -> Div {
    div()
        .flex()
        .flex_col()
        .child(heading("會員福利"))
        .when(items.is_empty(), |d| d.child(empty(p)))
        .children(items.iter().take(LIST_LIMIT).map(|item| {
            let quiet = item.status.is_some();
            let status = item.status.as_ref().map(|status| {
                let (fg, bg) = tone(p, status_tone(status));
                chip(status.clone(), fg, bg)
            });
            field(
                p,
                item.label.clone(),
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_1()
                    .children(status)
                    .children(item.notes.iter().map(|note| {
                        div()
                            .when(quiet, |d| d.text_xs().text_color(p.muted))
                            .child(note.clone())
                    })),
            )
        }))
        .children(more(p, items.len()))
}

/// 登入狀態：憑證的到期時間與各活動的綁定情況。
fn login_section(m: &Model, p: &Palette) -> Div {
    let account = &m.account;
    let expiry = account.expires.map(|expires| {
        let days = (expires.with_timezone(&chrono::Utc) - chrono::Utc::now()).num_days();
        let left = if days < 0 {
            "已過期".to_owned()
        } else {
            format!("剩 {days} 天")
        };
        field(
            p,
            "憑證到期",
            div()
                .when(days < 3, |d| d.text_color(p.warn))
                .child(format!("{}（{left}）", expires.format("%m-%d %H:%M"))),
        )
    });
    let sites = div()
        .flex()
        .flex_wrap()
        .gap_2()
        .children(account.sites.iter().map(|(name, saved)| {
            if *saved {
                chip(format!("✓ {name}"), p.good, p.good_soft)
            } else {
                chip(format!("未綁定 {name}"), p.muted, p.neutral_soft)
            }
        }));
    div()
        .flex()
        .flex_col()
        .child(heading("登入狀態"))
        .children(expiry)
        .child(field(p, "活動綁定", sites))
        .when_some(account.error.clone(), |d, e| {
            d.child(div().py_1().text_sm().text_color(p.warn).child(e))
        })
}

impl Dashboard {
    /// 總覽的名片區：還沒綁定時是新手引導，綁定後是目前角色的名片。
    pub(super) fn member_section(&self, m: &Model, p: &Palette, cx: &Context<Self>) -> Div {
        if m.account.sites.iter().all(|(_, saved)| !saved) {
            self.onboarding(m, p, cx)
        } else {
            self.role_card(m, p, cx)
        }
    }

    /// 新手引導：綁定成功會立刻執行一次，所以任務與抽獎張數要在綁定前先確認。
    fn onboarding(&self, m: &Model, p: &Palette, cx: &Context<Self>) -> Div {
        let now = chrono::Utc::now().fixed_offset();
        let active: Vec<_> = m
            .settings
            .tasks
            .iter()
            .filter(|task| {
                task.enabled
                    && task.job.site().is_some()
                    && task.job.window_state(now) == WindowState::Active
            })
            .map(|task| task.job)
            .collect();
        let names: Vec<_> = active.iter().map(|job| job.name()).collect();
        let title = if m.binding {
            "等待官網綁定"
        } else {
            "綁定角色，開始領取每日福利"
        };
        let instruction = if m.binding {
            "請在專用瀏覽器登入、完成驗證並選擇角色。綁定成功後，這裡會顯示角色名片與執行結果。"
                .into()
        } else if names.is_empty() {
            "目前沒有啟用的官網任務。綁定後可查看角色名片。".into()
        } else {
            format!("綁定後會立即執行：{}。", names.join("、"))
        };
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded_xl()
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().text_sm().text_color(p.muted).child(instruction))
            .when(!m.binding && active.contains(&Job::Anniversary2026), |d| {
                d.child(self.tickets(m, p))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button(
                        &self.runtime,
                        p,
                        "onboard-bind",
                        if m.binding {
                            "等待綁定中"
                        } else {
                            "前往官網綁定"
                        },
                        Action::Bind,
                        true,
                        !m.busy && !m.binding,
                    ))
                    .child(pressable(
                        p,
                        "onboard-settings",
                        "調整任務",
                        false,
                        true,
                        cx.listener(|this, _, window, cx| {
                            this.show(super::Page::Settings, window, cx)
                        }),
                    )),
            )
            .when_some(m.account.error.clone(), |d, e| {
                d.child(div().text_sm().text_color(p.warn).child(e))
            })
    }

    /// 抽獎張數加減器；與設定頁共用同一份設定。
    fn tickets(&self, m: &Model, p: &Palette) -> Div {
        let value = m.settings.tickets;
        let small = |id: &'static str, sign: &'static str, name: &'static str, action, dim| {
            let runtime = self.runtime.clone();
            let focus = p.accent;
            div()
                .id(id)
                .role(Role::Button)
                .aria_label(name)
                .accessibility_id(id)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .size_8()
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .bg(p.accent_soft)
                .text_color(p.accent)
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .hover(|s| s.opacity(0.8))
                .focus(move |s| s.border_color(focus))
                .when(dim, |d| d.opacity(0.45))
                .on_click(move |_, _, _| runtime.act(action))
                .child(sign)
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().text_xs().text_color(p.muted).child("抽獎張數"))
            .child(small(
                "onboard-tickets-down",
                "−",
                "減少抽獎張數",
                Action::TicketsDown,
                value <= 1,
            ))
            .child(
                div()
                    .w(px(36.))
                    .flex()
                    .justify_center()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(value.to_string()),
            )
            .child(small(
                "onboard-tickets-up",
                "+",
                "增加抽獎張數",
                Action::TicketsUp,
                value >= MAX_TICKETS,
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("（1～{MAX_TICKETS} 張）")),
            )
    }

    /// 目前角色的會員名片：縮圖與摘要；展開後是分組的完整內容與匯出。
    fn role_card(&self, m: &Model, p: &Palette, cx: &Context<Self>) -> Div {
        let accent = m.effective_accent();
        let shown = current(m);
        let stale = m.profile.is_some() && shown.is_none();
        let art = accent.art().map(|art| {
            img(art)
                .absolute()
                .bottom_0()
                .right(px(-20.))
                .w(px(168.))
                .h(px(224.))
                .object_fit(ObjectFit::Contain)
                .opacity(0.16)
        });
        div()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_xl()
            .shadow_sm()
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .children(art)
            .child(self.card_header(m, p, shown.is_some()))
            .child(self.identity(m, p, shown.as_ref(), accent, cx))
            .children(shown.as_ref().map(|card| summaries(p, card)))
            .child(self.card_notes(m, p, stale))
            .child(self.card_footer(p, shown.is_some(), cx))
            .children(
                shown
                    .as_ref()
                    .filter(|_| self.card_open)
                    .map(|card| self.expanded(m, p, card, cx)),
            )
    }

    /// 標題列：最近更新時間與「更新名片」。
    fn card_header(&self, m: &Model, p: &Palette, has_card: bool) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.muted)
                    .child("會員名片"),
            )
            .when_some(m.profile_updated.filter(|_| has_card), |d, at| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("更新於 {}", updated_at(at))),
                )
            })
            .child(button(
                &self.runtime,
                p,
                "member-refresh",
                "更新名片",
                Action::RefreshProfile,
                false,
                !m.binding,
            ))
    }

    /// 頭像、角色名稱、流派與會員稱號、伺服器與幫會、UID 與簽名。
    fn identity(
        &self,
        m: &Model,
        p: &Palette,
        shown: Option<&Card<'_>>,
        accent: Accent,
        cx: &Context<Self>,
    ) -> Div {
        let (name, uid, server) = match shown {
            Some(card) => (card.name, card.uid, card.server),
            None => (
                m.account.role.as_deref().unwrap_or("尚未取得角色資料"),
                m.account.uid.as_deref(),
                m.account.server.as_deref(),
            ),
        };
        let guild = shown.and_then(|card| card.guild);
        let school = shown.and_then(|card| card.school);
        let school_accent = school.and_then(accent_of);
        // 名片屬於別的角色時，連頭像也不使用。
        let image = shown.and(m.avatar.as_ref());
        let chips = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .children(school.map(|label| school_chip(p, label, school_accent)))
            .children(
                shown
                    .and_then(|card| card.title)
                    .map(|title| chip(title.to_owned(), p.accent, p.accent_soft)),
            );
        let labelled = |label: &'static str, value: &str| {
            div()
                .flex()
                .gap_2()
                .child(div().text_color(p.muted).child(label))
                .child(value.to_owned())
        };
        div()
            .flex()
            .items_start()
            .gap_3()
            .child(avatar(p, image, school_accent.unwrap_or(accent), 64.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(name.to_owned()),
                    )
                    .child(chips)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_x_4()
                            .text_sm()
                            .children(server.map(|server| labelled("伺服器", server)))
                            .children(guild.map(|guild| labelled("幫會", guild))),
                    )
                    .when_some(uid, |d, uid| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .child(div().text_color(p.muted).child("UID"))
                                .child(self.uid_value(p, uid, cx)),
                        )
                    })
                    .when_some(shown.and_then(|card| card.signature), |d, signature| {
                        d.child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .line_clamp(2)
                                .child(signature.to_owned()),
                        )
                    }),
            )
    }

    /// UID 與「複製」按鈕；複製後顯示「已複製」。
    fn uid_value(&self, p: &Palette, uid: &str, cx: &Context<Self>) -> Div {
        let value = uid.to_owned();
        let copied = self.copied.as_deref() == Some(uid);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(div().text_sm().child(uid.to_owned()))
            .child(mini(
                p,
                "member-copy-uid",
                "複製",
                cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                    this.copied = Some(value.clone());
                    cx.notify();
                }),
            ))
            .when(copied, |d| {
                d.child(div().text_xs().text_color(p.good).child("已複製"))
            })
    }

    /// 重新綁定提示、綁定進度與更新狀態。
    fn card_notes(&self, m: &Model, p: &Palette, stale: bool) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(m.profile_needs_binding, |d| {
                d.child(banner(
                    "會員中心的登入已失效，請按下方的「重新綁定」後再更新名片。".to_owned(),
                    p.warn,
                    p.warn_soft,
                ))
            })
            .when(m.binding, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.accent)
                        .child("正在綁定：請在專用瀏覽器完成登入與角色綁定。"),
                )
            })
            .when(stale, |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.warn)
                        .child("保存的名片屬於另一個角色，請更新名片。"),
                )
            })
            .when(m.profile.is_none() && m.profile_message.is_empty(), |d| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child("尚未讀取會員名片，按「更新名片」。"),
                )
            })
            .when(!m.profile_message.is_empty(), |d| {
                let color = if m.profile_needs_binding {
                    p.warn
                } else {
                    p.muted
                };
                d.child(
                    div()
                        .text_xs()
                        .text_color(color)
                        .child(m.profile_message.clone()),
                )
            })
    }

    /// 展開或收合完整名片，以及在內嵌分頁開啟官網會員中心。
    fn card_footer(&self, p: &Palette, has_card: bool, cx: &Context<Self>) -> Div {
        let open = self.card_open && has_card;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .when(has_card, |d| {
                d.child(
                    pressable(
                        p,
                        "member-toggle",
                        if open {
                            "收合名片"
                        } else {
                            "展開完整名片"
                        },
                        false,
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.card_open = !this.card_open;
                            cx.notify();
                        }),
                    )
                    .aria_expanded(open),
                )
            })
            .child(pressable(
                p,
                "member-open",
                "會員中心",
                false,
                true,
                cx.listener(|this, _, window, cx| this.open_page(Site::Vip.page(), window, cx)),
            ))
    }

    /// 展開後的完整內容：角色資料、會員福利、攜友活動、登入狀態，最後是匯出。
    fn expanded(&self, m: &Model, p: &Palette, card: &Card<'_>, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_5()
            .pt_4()
            .border_t_1()
            .border_color(p.border)
            .child(section(p, "角色資料", &card.role_rows()))
            .child(benefit_section(p, &card.benefit_rows()))
            .child(section(p, "攜友活動", card.friends))
            .child(login_section(m, p))
            .child(self.export_panel(m, p, cx))
    }

    /// 匯出面板：勾選要放進圖片的內容，再選擇存檔位置。
    fn export_panel(&self, m: &Model, p: &Palette, cx: &Context<Self>) -> Div {
        let busy = self.export.busy;
        let choices = Part::ALL
            .into_iter()
            .filter(|part| *part != Part::Avatar || m.avatar.is_some())
            .map(|part| self.export_choice(p, part, cx));
        let result = self.export.note.as_ref().map(|note| match note {
            Ok(path) => {
                let saved = path.clone();
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.good)
                            .child(format!("已匯出：{}", path.display())),
                    )
                    .child(mini(
                        p,
                        "export-reveal",
                        "在資料夾中顯示",
                        move |_, _, cx| cx.reveal_path(&saved),
                    ))
            }
            Err(message) => div().text_sm().text_color(p.warn).child(message.clone()),
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(p.border)
            .child(heading("匯出角色名片"))
            .child(div().text_xs().text_color(p.muted).child(
                "角色名稱、伺服器、幫會、UID 與流派一定會放進圖片，其他內容可以點選加入或移除。",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(p.muted).child("格式"))
                    .children(Format::ALL.map(|format| self.export_format(p, format, cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(div().text_xs().text_color(p.muted).child("內容"))
                    .children(choices)
                    .child(pressable(
                        p,
                        "export-save",
                        if busy { "選擇檔案中…" } else { "匯出" },
                        true,
                        !busy,
                        cx.listener(|this, _, _, cx| this.start_export(cx)),
                    )),
            )
            .children(result)
    }

    /// 匯出格式的單選標籤。
    fn export_format(&self, p: &Palette, format: Format, cx: &Context<Self>) -> Stateful<Div> {
        let on = self.export.format == format;
        let (fg, bg) = if on {
            (p.on_accent, p.accent)
        } else {
            (p.muted, p.neutral_soft)
        };
        let focus = p.text;
        let id = format!("export-format-{}", format.extension());
        div()
            .id(SharedString::from(id.clone()))
            .role(Role::RadioButton)
            .aria_label(format.label())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .accessibility_id(SharedString::from(id))
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .px_3()
            .py_1()
            .rounded_full()
            .text_xs()
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.opacity(0.85))
            .focus(move |s| s.border_color(focus))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.export.format = format;
                cx.notify();
            }))
            .child(format.label())
    }
    /// 匯出內容的勾選標籤：選取時以主題色顯示並加上勾號。
    fn export_choice(&self, p: &Palette, part: Part, cx: &Context<Self>) -> Stateful<Div> {
        let on = self.export.options.on(part);
        let (fg, bg) = if on {
            (p.accent, p.accent_soft)
        } else {
            (p.muted, p.neutral_soft)
        };
        let focus = p.text;
        div()
            .id(part.id())
            .role(Role::CheckBox)
            .aria_label(part.label())
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .accessibility_id(part.id())
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .px_3()
            .py_1()
            .rounded_full()
            .text_xs()
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.opacity(0.8))
            .focus(move |s| s.border_color(focus))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.export.options.flip(part);
                cx.notify();
            }))
            .child(if on {
                format!("✓ {}", part.label())
            } else {
                part.label().to_owned()
            })
    }

    /// 開啟存檔視窗，把目前勾選的內容寫成 SVG；寫檔在背景進行，不卡住介面。
    fn start_export(&mut self, cx: &mut Context<Self>) {
        if self.export.busy {
            return;
        }
        let (options, format) = (self.export.options, self.export.format);
        let runtime = self.runtime.clone();
        let m = runtime.model();
        let date = chrono::Utc::now()
            .with_timezone(&taipei())
            .format("%Y-%m-%d")
            .to_string();
        let prepared = current(&m).map(|card| {
            let sheet = card.sheet(options, m.avatar.as_ref(), m.effective_accent(), date);
            (card.name.to_owned(), sheet)
        });
        drop(m);
        let Some((name, sheet)) = prepared else {
            self.export.note = Some(Err("目前沒有可匯出的名片，請先更新名片。".to_owned()));
            cx.notify();
            return;
        };
        let dir = self.export.dir.clone().unwrap_or_else(home);
        let file = file_name(&name, format.extension());
        let picked = cx.prompt_for_new_path(&dir, Some(file.as_str()));
        self.export.busy = true;
        self.export.note = None;
        cx.spawn(async move |this, cx| {
            let note = match picked.await {
                Ok(Ok(Some(path))) => {
                    let (path, renamed) = with_extension(path, format.extension());
                    if renamed && path.exists() {
                        Some(Err(format!("已有同名檔案，未覆寫：{}", path.display())))
                    } else {
                        let target = path.clone();
                        let saved = cx
                            .background_executor()
                            .spawn(async move { card_export::save(&target, format, &sheet) })
                            .await;
                        Some(saved.map(|()| path).map_err(|e| format!("匯出失敗：{e:#}")))
                    }
                }
                Ok(Ok(None)) | Err(_) => None,
                Ok(Err(e)) => Some(Err(format!("無法開啟存檔視窗：{e:#}"))),
            };
            let _ = this.update(cx, |this, cx| {
                this.export.busy = false;
                if let Some(Ok(path)) = &note {
                    this.export.dir = path.parent().map(Path::to_path_buf);
                }
                this.export.note = note;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(label: &str, value: &str) -> (String, String) {
        (label.to_owned(), value.to_owned())
    }

    fn card<'a>(
        details: &'a [(String, String)],
        benefits: &'a [(String, String)],
        friends: &'a [(String, String)],
    ) -> Card<'a> {
        Card {
            name: "某某",
            uid: Some("20481024"),
            server: Some("緣定今生"),
            school: Some("素問"),
            guild: Some("清風寨"),
            title: Some("把酒臨風"),
            signature: Some("清風徐來"),
            claimable: Some(1),
            details,
            benefits,
            friends,
        }
    }

    #[test]
    fn role_rows_skip_repeated_fields_and_tidy_values() {
        let details = [
            pair("會員等級", "4"),
            pair("累計登入天數", "650"),
            pair("名片稱謂", "金蘭宿契笑聽絃"),
            pair("段位・副本", "宗師三階（等級 1，子等級 3）"),
            pair("段位・閒趣", "子等級 2"),
            pair("段位", "未提供（官網顯示：目前階段已過期）"),
            pair("角色等級（登入資料）", "87"),
            pair("職業編號（登入資料）", "6"),
            pair("下一會員等級", "臥看千山"),
            pair("所屬幫會", "清風寨"),
            pair("角色ID", "20481024"),
        ];
        assert_eq!(
            card(&details, &[], &[]).role_rows(),
            [
                pair("會員等級", "4 級，下一級：臥看千山"),
                pair("累計登入", "650 天"),
                pair("名片稱謂", "金蘭宿契笑聽絃"),
                pair("段位・副本", "宗師三階"),
                pair("段位・閒趣", "子等級 2"),
                pair("段位", "未提供（官網顯示：目前階段已過期）"),
                pair("角色等級", "87"),
            ]
        );
        let only_next = [pair("下一會員等級", "臥看千山")];
        assert_eq!(
            card(&only_next, &[], &[]).role_rows(),
            [pair("下一會員等級", "臥看千山")],
            "沒有會員等級時保留下一級"
        );
    }

    #[test]
    fn benefits_split_status_and_merge_login_milestones() {
        let details = [pair("累計登入天數", "650")];
        let benefits = [
            pair("登入里程碑進度", "已累計登入 650 天"),
            pair("已解鎖權益", "2 / 4"),
            pair(
                "日禮包",
                "類型：日禮包；狀態：已領取；獎勵：交子×5000；下一級：臥看千山（交子×8000）",
            ),
            pair("登入 100 天獎勵", "狀態：已領取；獎勵：玉華染×1"),
            pair("登入 600 天獎勵", "狀態：可領取；獎勵：聊天氣泡×1"),
            pair("登入 700 天獎勵", "狀態：未解鎖；獎勵：首頁主題×1"),
            pair("登入 800 天獎勵", "狀態：未解鎖"),
        ];
        let card = card(&details, &benefits, &[]);
        let rows = card.benefit_rows();
        let labels: Vec<_> = rows.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["已解鎖權益", "日禮包", "登入獎勵"]);
        assert_eq!(rows[0].brief(), "2 / 4");
        assert_eq!(rows[1].status.as_deref(), Some("已領取"));
        assert_eq!(
            rows[1].notes,
            ["獎勵：交子×5000", "下一級：臥看千山（交子×8000）"]
        );
        assert_eq!(
            rows[2],
            Benefit {
                label: "登入獎勵".to_owned(),
                status: Some("可領取".to_owned()),
                notes: vec![
                    "可領取：600 天（聊天氣泡×1）".to_owned(),
                    "下一個：700 天（首頁主題×1）".to_owned(),
                ],
            }
        );
        let without_days = super::tests::card(&[], &benefits, &[]);
        assert_eq!(
            without_days.benefit_rows()[0].label,
            "登入里程碑進度",
            "角色資料沒有累計登入天數時保留里程碑進度"
        );
    }

    #[test]
    fn export_sheet_always_has_identity_and_follows_choices() {
        let details = [
            pair("會員等級", "4"),
            pair("下一會員等級", "臥看千山"),
            pair("累計登入天數", "650"),
            pair("角色等級（登入資料）", "87"),
            pair("段位・副本", "宗師三階（等級 1，子等級 3）"),
            pair("名片稱謂", "金蘭宿契"),
        ];
        let benefits = [pair(
            "日禮包",
            "類型：日禮包；狀態：已領取；獎勵：交子×5000",
        )];
        let friends = [pair("本期活動", "進行中")];
        let card = card(&details, &benefits, &friends);
        let sheet = card.sheet(
            Options::default(),
            None,
            Accent::default(),
            "2026-12-10".into(),
        );
        assert_eq!(
            sheet.identity,
            [
                pair("伺服器", "緣定今生"),
                pair("幫會", "清風寨"),
                pair("UID", "20481024")
            ]
        );
        assert_eq!(
            sheet.stats,
            [
                pair("角色等級", "87"),
                pair("會員等級", "4 級"),
                pair("累計登入", "650 天")
            ]
        );
        assert_eq!(sheet.ranks, [pair("副本", "宗師三階")]);
        assert_eq!(
            sheet.details,
            [
                pair("下一會員等級", "臥看千山"),
                pair("名片稱謂", "金蘭宿契")
            ]
        );
        assert_eq!(
            sheet.sections,
            [
                (
                    "會員福利".to_owned(),
                    vec![pair("日禮包", "已領取；獎勵：交子×5000")]
                ),
                ("攜友活動".to_owned(), vec![pair("本期活動", "進行中")]),
            ]
        );
        assert_eq!(sheet.signature.as_deref(), Some("清風徐來"));
        assert!(sheet.icon.is_some(), "流派有對應主題時放入流派圖示");

        let mut none = Options::default();
        for part in Part::ALL {
            none.flip(part);
        }
        let bare = card.sheet(none, None, Accent::default(), String::new());
        assert_eq!(bare.identity, sheet.identity, "角色身分一定匯出");
        assert!(
            bare.signature.is_none()
                && bare.stats.is_empty()
                && bare.ranks.is_empty()
                && bare.details.is_empty()
                && bare.sections.is_empty()
        );
    }

    #[test]
    fn save_path_and_file_name_follow_the_format() {
        assert_eq!(
            with_extension(PathBuf::from("a.PNG"), "png"),
            (PathBuf::from("a.PNG"), false)
        );
        assert_eq!(
            with_extension(PathBuf::from("名片"), "svg"),
            (PathBuf::from("名片.svg"), true)
        );
        assert_eq!(
            with_extension(PathBuf::from("名片.txt"), "png"),
            (PathBuf::from("名片.txt.png"), true)
        );
        assert_eq!(file_name("某某", "png"), "某某-角色名片.png");
        assert_eq!(
            file_name(r#"a/b\c:d*e?f"g<h>i|j"#, "svg"),
            "abcdefghij-角色名片.svg"
        );
        assert_eq!(file_name(" . ", "png"), "角色名片.png");
    }
}
