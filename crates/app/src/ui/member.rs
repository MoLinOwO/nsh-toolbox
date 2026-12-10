//! 總覽頁的會員名片與新手引導。
//!
//! 縮圖顯示目前角色、福利與攜友摘要；展開後列出名片的全部欄位，並可選擇內容匯出成 SVG。
//! UID 與幫會屬於敏感資料：匯出時各自獨立開關、預設不匯出，明細裡名稱像 UID 或幫會的列
//! 也不會夾帶出去。頭像一律使用本機快取的圖片，介面不會自己連線載入頭像網址。
use super::{Dashboard, banner, button, chip, pressable, tone};
use crate::{
    card_export,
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
/// 取代敏感資料的遮蔽字串。
const MASK: &str = "＊＊＊";
/// 太短的 UID 或幫會名稱無法在其他文字中可靠辨認，不做遮蔽，只靠欄位名稱分流。
const MIN_UID: usize = 4;
const MIN_GUILD: usize = 2;

/// 匯出名片時可以勾選的內容；UID 與幫會是敏感資料，各自獨立開關。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Avatar,
    Signature,
    Details,
    Benefits,
    Friends,
    Uid,
    Guild,
}

impl Part {
    const GENERAL: [Self; 5] = [
        Self::Avatar,
        Self::Signature,
        Self::Details,
        Self::Benefits,
        Self::Friends,
    ];
    const SENSITIVE: [Self; 2] = [Self::Uid, Self::Guild];

    fn id(self) -> &'static str {
        match self {
            Self::Avatar => "export-avatar",
            Self::Signature => "export-signature",
            Self::Details => "export-details",
            Self::Benefits => "export-benefits",
            Self::Friends => "export-friends",
            Self::Uid => "export-uid",
            Self::Guild => "export-guild",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Avatar => "角色頭像",
            Self::Signature => "個性簽名",
            Self::Details => "其他資料",
            Self::Benefits => "會員福利",
            Self::Friends => "攜友摘要",
            Self::Uid => "角色 UID",
            Self::Guild => "幫會",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Self::Avatar => "內嵌已驗證、保存在本機的頭像圖片",
            Self::Signature => "名片上的簽名文字",
            Self::Details => "會員等級、累計登入天數、賽季與段位等",
            Self::Benefits => "福利名稱與領取狀態",
            Self::Friends => "攜友活動的摘要",
            Self::Uid => "可用來辨識你的角色，分享前請確認",
            Self::Guild => "所屬幫會名稱",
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
    uid: bool,
    guild: bool,
}

impl Default for Options {
    /// 一般資料預設都匯出；UID 與幫會要自己開啟。
    fn default() -> Self {
        Self {
            avatar: true,
            signature: true,
            details: true,
            benefits: true,
            friends: true,
            uid: false,
            guild: false,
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
            Part::Uid => self.uid,
            Part::Guild => self.guild,
        }
    }

    fn flip(&mut self, part: Part) {
        let flag = match part {
            Part::Avatar => &mut self.avatar,
            Part::Signature => &mut self.signature,
            Part::Details => &mut self.details,
            Part::Benefits => &mut self.benefits,
            Part::Friends => &mut self.friends,
            Part::Uid => &mut self.uid,
            Part::Guild => &mut self.guild,
        };
        *flag = !*flag;
    }
}

/// 名片匯出的勾選項目與進度。
#[derive(Default)]
pub(super) struct Export {
    options: Options,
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

/// 明細列的名稱是不是在講 UID 或幫會；這類資料只走各自的開關。
fn kind(label: &str) -> Option<Part> {
    let label = label.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| label.contains(*word));
    if label == "id"
        || has(&[
            "uid",
            "角色id",
            "角色 id",
            "角色編號",
            "角色编号",
            "玩家id",
            "玩家 id",
        ])
    {
        Some(Part::Uid)
    } else if has(&[
        "幫會", "帮会", "公會", "公会", "工會", "幫派", "帮派", "guild",
    ]) {
        Some(Part::Guild)
    } else {
        None
    }
}

fn pairs(items: &[(String, String)], general_only: bool) -> Vec<(&str, &str)> {
    items
        .iter()
        .filter(|(label, _)| !general_only || kind(label).is_none())
        .map(|(label, value)| (label.as_str(), value.as_str()))
        .collect()
}

/// 把清單加進匯出列；超過上限的部分以一列說明取代。
fn push(put: &mut impl FnMut(&str, &str), title: &str, prefix: &str, items: &[(&str, &str)]) {
    for (label, value) in items.iter().take(EXPORT_LIMIT) {
        put(&format!("{prefix}{label}"), value);
    }
    if items.len() > EXPORT_LIMIT {
        put(
            title,
            &format!("另有 {} 項未列出", items.len() - EXPORT_LIMIT),
        );
    }
}

impl Card<'_> {
    /// 匯出的列，順序固定：一般資料、清單，最後才是各自獨立的 UID 與幫會。
    ///
    /// 明細裡名稱像 UID 或幫會的列不會放進一般列。沒開啟對應開關時，這兩個值在其他欄位
    /// （簽名、明細、清單）裡出現也會被遮蔽，關閉的敏感資料不會從別處夾帶出去。
    fn rows(&self, options: Options) -> Vec<(String, String)> {
        let stored = |part: Part| {
            self.details
                .iter()
                .find(|(label, value)| kind(label) == Some(part) && !value.trim().is_empty())
                .map(|(_, value)| value.trim())
        };
        let uid = self.uid.or_else(|| stored(Part::Uid));
        let guild = self.guild.or_else(|| stored(Part::Guild));
        let hidden: Vec<&str> = [
            uid.filter(|s| !options.uid && s.chars().count() >= MIN_UID),
            guild.filter(|s| !options.guild && s.chars().count() >= MIN_GUILD),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut rows = Vec::new();
        let mut put = |label: &str, value: &str| {
            let value = hidden
                .iter()
                .fold(value.to_owned(), |acc, secret| acc.replace(*secret, MASK));
            rows.push((label.to_owned(), value));
        };
        for (label, value) in [
            ("伺服器", self.server),
            ("流派", self.school),
            ("會員稱號", self.title),
        ] {
            if let Some(value) = value {
                put(label, value);
            }
        }
        if let Some(n) = self.claimable {
            put("可領取福利", &format!("{n} 項"));
        }
        if options.signature
            && let Some(signature) = self.signature
        {
            put("簽名", signature);
        }
        if options.details {
            push(&mut put, "其他資料", "", &pairs(self.details, true));
        }
        if options.benefits {
            push(&mut put, "會員福利", "福利・", &pairs(self.benefits, false));
        }
        if options.friends {
            push(&mut put, "攜友摘要", "攜友・", &pairs(self.friends, false));
        }
        if options.uid
            && let Some(uid) = uid
        {
            put("角色 UID", uid);
        }
        if options.guild
            && let Some(guild) = guild
        {
            put("幫會", guild);
        }
        rows
    }
}

/// 存檔視窗預設的檔名：角色名稱去掉不能用在檔名的字元。
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c))
        .take(40)
        .collect();
    let clean = clean.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if clean.is_empty() {
        "角色名片.svg".to_owned()
    } else {
        format!("{clean}-角色名片.svg")
    }
}

/// 存檔視窗不限副檔名；不是 .svg 就補上，並回報有沒有改檔名（改過的檔名系統沒有確認過覆寫）。
fn with_svg(path: PathBuf) -> (PathBuf, bool) {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
    {
        return (path, false);
    }
    let mut name = path.into_os_string();
    name.push(".svg");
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

/// 一整列可點的開關；與設定頁的開關外觀相同，但點擊動作與說明文字都可以自訂。
fn toggle(
    p: &Palette,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    on: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let label = label.into();
    let (track, knob) = if on {
        (p.accent, p.on_accent)
    } else {
        (p.border, p.surface)
    };
    let focus = p.accent;
    let hover = p.hover;
    div()
        .id(id.clone())
        .role(Role::Switch)
        .aria_label(label.clone())
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .accessibility_id(id)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .hover(move |s| s.bg(hover))
        .focus(move |s| s.border_color(focus))
        .on_click(on_click)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().text_sm().child(label))
                .child(div().text_xs().text_color(p.muted).child(hint.into())),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .w(px(38.))
                .h(px(22.))
                .p(px(3.))
                .rounded_full()
                .bg(track)
                .when(on, |d| d.justify_end())
                .child(div().size(px(16.)).rounded_full().bg(knob)),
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
                .when(!items.is_empty(), |d| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("{} 項", items.len())),
                    )
                })
                .children(badge),
        )
        .when(items.is_empty(), |d| {
            d.child(div().text_xs().text_color(p.muted).child("沒有資料"))
        })
        .children(items.iter().take(PREVIEW).map(|(name, value)| {
            let line = if value.is_empty() {
                name.clone()
            } else {
                format!("{name}　{value}")
            };
            div().text_xs().text_color(p.muted).truncate().child(line)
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
    div()
        .flex()
        .flex_wrap()
        .gap_3()
        .child(summary(
            p,
            "會員福利",
            card.benefits,
            card.claimable.map(|n| claimable_chip(p, n)),
        ))
        .child(summary(p, "攜友摘要", card.friends, None))
}

/// 展開檢視的一個欄位：名稱在左、內容在右，窄視窗時內容換到下一行。
fn field(p: &Palette, label: &'static str, value: Div) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_2()
        .py_1()
        .border_b_1()
        .border_color(p.border)
        .child(
            div()
                .w(px(88.))
                .flex_shrink_0()
                .text_sm()
                .text_color(p.muted)
                .child(label),
        )
        .child(div().flex_1().min_w(px(140.)).text_sm().child(value))
}

/// 展開檢視的清單：標題與筆數，每項一列。
fn list_section(p: &Palette, title: &'static str, items: &[(String, String)]) -> Div {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .pb_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("{} 項", items.len())),
                ),
        )
        .when(items.is_empty(), |d| {
            d.child(div().text_sm().text_color(p.muted).child("沒有資料"))
        })
        .children(items.iter().take(LIST_LIMIT).map(|(name, value)| {
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .py_1()
                .border_b_1()
                .border_color(p.border)
                .text_sm()
                .child(div().flex_1().min_w(px(120.)).child(name.clone()))
                .when(!value.is_empty(), |d| {
                    d.child(div().text_color(p.muted).child(value.clone()))
                })
        }))
        .when(items.len() > LIST_LIMIT, |d| {
            d.child(
                div()
                    .text_sm()
                    .text_color(p.muted)
                    .child(format!("…另有 {} 項", items.len() - LIST_LIMIT)),
            )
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

    /// 目前角色的會員名片：縮圖、摘要、更新與主題配合；展開後是完整內容與匯出。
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
            .child(self.card_header(p, shown.is_some(), cx))
            .child(self.identity(m, p, shown.as_ref(), accent, cx))
            .children(shown.as_ref().map(|card| summaries(p, card)))
            .child(self.card_notes(m, p, stale, shown.is_some()))
            .child(self.card_actions(m, p))
            .children(self.follow_school(m, p, shown.as_ref()))
            .children(
                shown
                    .as_ref()
                    .filter(|_| self.card_open)
                    .map(|card| self.expanded(m, p, card, cx)),
            )
    }

    fn card_header(&self, p: &Palette, has_card: bool, cx: &Context<Self>) -> Div {
        let open = self.card_open && has_card;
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
            .when(has_card, |d| {
                d.child(
                    pressable(
                        p,
                        "member-toggle",
                        if open { "收合" } else { "展開完整名片" },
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
    }

    /// 頭像、角色名稱、流派與會員稱號、伺服器、UID 與簽名。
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
                    .when_some(server, |d, server| {
                        d.child(
                            div()
                                .text_sm()
                                .text_color(p.muted)
                                .truncate()
                                .child(format!("伺服器　{server}")),
                        )
                    })
                    .when_some(uid, |d, uid| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(div().text_sm().text_color(p.muted).child("UID"))
                                .child(self.uid_value(p, uid, "member-copy-uid", cx)),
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
    fn uid_value(&self, p: &Palette, uid: &str, id: &'static str, cx: &Context<Self>) -> Div {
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
                id,
                "複製 UID",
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

    /// 重新綁定提示、綁定進度、更新狀態與最近更新時間。
    fn card_notes(&self, m: &Model, p: &Palette, stale: bool, has_card: bool) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .when(m.profile_needs_binding, |d| {
                d.child(
                    banner(
                        "會員中心的登入已失效，需要重新綁定才能更新名片。".to_owned(),
                        p.warn,
                        p.warn_soft,
                    )
                    .child(button(
                        &self.runtime,
                        p,
                        "member-rebind",
                        "重新綁定",
                        Action::Bind,
                        true,
                        !m.busy && !m.binding,
                    )),
                )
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
            .when_some(m.profile_updated.filter(|_| has_card), |d, at| {
                d.child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("更新於 {}", updated_at(at))),
                )
            })
    }

    /// 手動更新名片，以及前往官網會員中心處理需要親自確認的項目。
    fn card_actions(&self, m: &Model, p: &Palette) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(button(
                &self.runtime,
                p,
                "member-refresh",
                "更新名片",
                Action::RefreshProfile,
                false,
                !m.binding,
            ))
            .child(pressable(
                p,
                "member-open",
                "開啟會員中心",
                false,
                true,
                |_, _, cx| cx.open_url(Site::Vip.page()),
            ))
    }

    /// 讓介面跟隨角色流派的開關；名片沒有流派時不顯示。
    fn follow_school(
        &self,
        m: &Model,
        p: &Palette,
        shown: Option<&Card<'_>>,
    ) -> Option<Stateful<Div>> {
        let school = shown?.school?;
        let hint = if accent_of(school).is_none() {
            format!("找不到「{school}」對應的流派主題，維持目前設定")
        } else if m.settings.follow_school {
            format!("目前套用「{school}」的配色與人物圖；手選流派可固定外觀")
        } else {
            format!("開啟後套用「{school}」的配色與人物圖")
        };
        let runtime = self.runtime.clone();
        Some(toggle(
            p,
            "member-follow-school",
            "跟隨角色流派",
            hint,
            m.settings.follow_school,
            move |_, _, _| runtime.act(Action::FollowSchool),
        ))
    }

    /// 展開後的完整內容：全部欄位與清單，最後是匯出。
    fn expanded(&self, m: &Model, p: &Palette, card: &Card<'_>, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .pt_4()
            .border_t_1()
            .border_color(p.border)
            .child(self.fields(m, p, card, cx))
            .child(list_section(p, "其他資料", card.details))
            .child(list_section(p, "會員福利", card.benefits))
            .child(list_section(p, "攜友摘要", card.friends))
            .child(self.export_panel(m, p, cx))
    }

    fn fields(&self, m: &Model, p: &Palette, card: &Card<'_>, cx: &Context<Self>) -> Div {
        let plain = |value: Option<&str>| match value {
            Some(value) => div().child(value.to_owned()),
            None => div().text_color(p.muted).child("—"),
        };
        div()
            .flex()
            .flex_col()
            .child(field(p, "角色名稱", plain(Some(card.name))))
            .child(field(
                p,
                "角色 UID",
                card.uid.map_or_else(
                    || plain(None),
                    |uid| self.uid_value(p, uid, "member-copy-uid-detail", cx),
                ),
            ))
            .child(field(p, "伺服器", plain(card.server)))
            .child(field(p, "流派", plain(card.school)))
            .child(field(p, "幫會", plain(card.guild)))
            .child(field(p, "會員稱號", plain(card.title)))
            .child(field(p, "個性簽名", plain(card.signature)))
            .child(field(
                p,
                "可領取福利",
                card.claimable
                    .map_or_else(|| plain(None), |n| plain(Some(&format!("{n} 項")))),
            ))
            .child(field(
                p,
                "最近更新",
                m.profile_updated
                    .map_or_else(|| plain(None), |at| plain(Some(&updated_at(at)))),
            ))
    }

    /// 匯出面板：勾選內容、選擇存檔位置。UID 與幫會獨立成一組。
    fn export_panel(&self, m: &Model, p: &Palette, cx: &Context<Self>) -> Div {
        let busy = self.export.busy;
        let general = Part::GENERAL
            .into_iter()
            .filter(|part| *part != Part::Avatar || m.avatar.is_some())
            .map(|part| self.export_toggle(p, part, cx));
        let sensitive = div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded_lg()
            .bg(p.warn_soft)
            .child(
                div()
                    .px_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.warn)
                    .child("敏感資料：預設不匯出，開啟後各自單獨列出"),
            )
            .children(Part::SENSITIVE.map(|part| self.export_toggle(p, part, cx)));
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
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("匯出角色名片（SVG）"),
            )
            .child(div().text_xs().text_color(p.muted).child(format!(
                "勾選要放進圖片的內容，再選擇存檔位置。每個清單最多匯出 {EXPORT_LIMIT} 項。"
            )))
            .children(general)
            .child(sensitive)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(pressable(
                        p,
                        "export-save",
                        if busy {
                            "選擇檔案中…"
                        } else {
                            "選擇位置並匯出"
                        },
                        true,
                        !busy,
                        cx.listener(|this, _, _, cx| this.start_export(cx)),
                    )),
            )
            .children(result)
    }

    fn export_toggle(&self, p: &Palette, part: Part, cx: &Context<Self>) -> Stateful<Div> {
        toggle(
            p,
            part.id(),
            part.label(),
            part.hint(),
            self.export.options.on(part),
            cx.listener(move |this, _, _, cx| {
                this.export.options.flip(part);
                cx.notify();
            }),
        )
    }

    /// 開啟存檔視窗，把目前勾選的內容寫成 SVG；寫檔在背景進行，不卡住介面。
    fn start_export(&mut self, cx: &mut Context<Self>) {
        if self.export.busy {
            return;
        }
        let options = self.export.options;
        let runtime = self.runtime.clone();
        let m = runtime.model();
        let prepared = current(&m).map(|card| {
            let avatar = options.avatar.then(|| m.avatar.clone()).flatten();
            (card.name.to_owned(), card.rows(options), avatar)
        });
        drop(m);
        let Some((name, rows, avatar)) = prepared else {
            self.export.note = Some(Err("目前沒有可匯出的名片，請先更新名片。".to_owned()));
            cx.notify();
            return;
        };
        let dir = self.export.dir.clone().unwrap_or_else(home);
        let file = file_name(&name);
        let picked = cx.prompt_for_new_path(&dir, Some(file.as_str()));
        self.export.busy = true;
        self.export.note = None;
        cx.spawn(async move |this, cx| {
            let note = match picked.await {
                Ok(Ok(Some(path))) => {
                    let (path, renamed) = with_svg(path);
                    if renamed && path.exists() {
                        Some(Err(format!("已有同名檔案，未覆寫：{}", path.display())))
                    } else {
                        let target = path.clone();
                        let saved = cx
                            .background_executor()
                            .spawn(async move {
                                card_export::save(
                                    &target,
                                    &name,
                                    &rows,
                                    avatar.as_deref().map(|image| image.bytes.as_slice()),
                                )
                            })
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
            school: Some("神相"),
            guild: Some("清風寨"),
            title: Some("閒雲自在"),
            signature: Some("清風寨第一，UID 20481024"),
            claimable: Some(2),
            details,
            benefits,
            friends,
        }
    }

    #[test]
    fn uid_and_guild_stay_out_of_the_export_unless_enabled() {
        let details = [
            pair("會員等級", "1"),
            pair("角色ID", "20481024"),
            pair("所屬幫會", "清風寨"),
            pair("備註", "加入清風寨，編號 20481024"),
        ];
        let card = card(&details, &[], &[]);
        let rows = card.rows(Options::default());
        let all = rows
            .iter()
            .map(|(label, value)| format!("{label}={value}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            !all.contains("20481024") && !all.contains("清風寨"),
            "關閉時 UID 與幫會不得出現在任何列：\n{all}"
        );
        assert!(rows.contains(&pair("會員等級", "1")));
        assert!(rows.contains(&pair("備註", "加入＊＊＊，編號 ＊＊＊")));
        assert!(rows.contains(&pair("簽名", "＊＊＊第一，UID ＊＊＊")));

        let shared = Options {
            uid: true,
            guild: true,
            ..Options::default()
        };
        let rows = card.rows(shared);
        assert_eq!(rows.iter().filter(|(_, v)| v == "20481024").count(), 1);
        assert_eq!(rows.iter().filter(|(_, v)| v == "清風寨").count(), 1);
        assert_eq!(
            rows[rows.len() - 2..].to_vec(),
            vec![pair("角色 UID", "20481024"), pair("幫會", "清風寨")],
            "UID 與幫會獨立成最後兩列"
        );
        assert!(rows.contains(&pair("簽名", "清風寨第一，UID 20481024")));
    }

    #[test]
    fn stored_uid_in_details_is_used_only_when_enabled() {
        let details = [pair("UID", "99887766")];
        let mut card = card(&details, &[], &[]);
        card.uid = None;
        card.guild = None;
        card.signature = Some("編號 99887766");
        let hidden = card.rows(Options::default());
        assert!(hidden.iter().all(|(_, v)| !v.contains("99887766")));
        let shared = card.rows(Options {
            uid: true,
            ..Options::default()
        });
        assert_eq!(shared.last(), Some(&pair("角色 UID", "99887766")));
    }

    #[test]
    fn lists_follow_their_toggles_and_are_capped() {
        let benefits: Vec<_> = (0..EXPORT_LIMIT + 3)
            .map(|i| pair(&format!("權益{i}"), "可領取"))
            .collect();
        let friends = [pair("本週攜友", "2 位")];
        let card = card(&[], &benefits, &friends);
        let rows = card.rows(Options::default());
        assert_eq!(
            rows.iter().filter(|(l, _)| l.starts_with("福利・")).count(),
            EXPORT_LIMIT
        );
        assert!(rows.contains(&pair("會員福利", "另有 3 項未列出")));
        assert!(rows.contains(&pair("攜友・本週攜友", "2 位")));
        let none = card.rows(Options {
            avatar: false,
            signature: false,
            details: false,
            benefits: false,
            friends: false,
            uid: false,
            guild: false,
        });
        assert_eq!(
            none.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(),
            ["伺服器", "流派", "會員稱號", "可領取福利"]
        );
    }

    #[test]
    fn save_path_and_file_name_are_safe() {
        assert_eq!(
            with_svg(PathBuf::from("a.SVG")),
            (PathBuf::from("a.SVG"), false)
        );
        assert_eq!(
            with_svg(PathBuf::from("名片")),
            (PathBuf::from("名片.svg"), true)
        );
        assert_eq!(
            with_svg(PathBuf::from("名片.txt")),
            (PathBuf::from("名片.txt.svg"), true)
        );
        assert_eq!(file_name("某某"), "某某-角色名片.svg");
        assert_eq!(
            file_name(r#"a/b\c:d*e?f"g<h>i|j"#),
            "abcdefghij-角色名片.svg"
        );
        assert_eq!(file_name(" . "), "角色名片.svg");
    }

    #[test]
    fn detail_labels_for_uid_and_guild_are_recognised() {
        for label in ["UID", "角色ID", "角色 ID", "ID", "角色編號", "玩家ID"] {
            assert!(kind(label) == Some(Part::Uid), "{label}");
        }
        for label in ["幫會", "所屬幫會", "公會名稱", "Guild"] {
            assert!(kind(label) == Some(Part::Guild), "{label}");
        }
        for label in ["會員等級", "賽季", "段位・副本", "角色等級（登入資料）"]
        {
            assert!(kind(label).is_none(), "{label}");
        }
    }
}
