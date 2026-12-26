//! 主視窗：左側導覽（總覽／紀錄／設定）、可自訂主題，以及原生系統匣選單。
mod controls;
mod log_view;
mod member;
mod settings;
mod sidebar;

use crate::{
    codes,
    runtime::{Action, Model, Runtime, UpdateState},
    summary::Tone,
    theme::Palette,
};
use anyhow::Result;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClickEvent, ClipboardItem, Context, Div, FontWeight,
    Global, IntoElement, QuitMode, Render, Rgba, Role, ScrollHandle, SharedString, Stateful,
    Subscription, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    base::{Scrollbar, ScrollbarMode},
    div,
    prelude::*,
    px, size,
};
use nsh_benefits_core::WindowState;
#[cfg(any(windows, test))]
use std::path::{Path, PathBuf};
use std::{sync::Arc, time::Duration};
use tray_icon::{
    Icon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

const TITLE: &str = "逆水寒丨工具箱";
#[cfg(windows)]
pub(crate) const FONT: &str = "Microsoft JhengHei UI";
#[cfg(not(windows))]
pub(crate) const FONT: &str = "Noto Sans CJK TC";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Page {
    Overview,
    Topup,
    Account,
    Guild,
    Log,
    Settings,
}

impl Page {
    const ALL: [Self; 6] = [
        Self::Overview,
        Self::Topup,
        Self::Account,
        Self::Guild,
        Self::Log,
        Self::Settings,
    ];

    fn home(self) -> Option<&'static str> {
        match self {
            Self::Topup | Self::Account => Some(codes::TOPUP),
            Self::Guild => Some("https://kk-community.seesomething842.chatgpt.site/"),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "總覽",
            Self::Topup => "儲值中心",
            Self::Account => "帳號儲值",
            Self::Guild => "幫會網站",
            Self::Log => "紀錄",
            Self::Settings => "設定",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Overview => "nav-overview",
            Self::Topup => "nav-topup",
            Self::Account => "nav-account-topup",
            Self::Guild => "kk-site",
            Self::Log => "nav-log",
            Self::Settings => "nav-settings",
        }
    }
}

/// 左側欄寬度；內嵌瀏覽器貼在它右邊。
const SIDEBAR: f32 = 196.;

#[cfg(any(windows, test))]
fn numeric_uid(uid: Option<&str>) -> Option<&str> {
    uid.filter(|uid| !uid.is_empty() && uid.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(any(windows, test))]
fn webview_data(profile: &Path, page: Page, uid: Option<&str>) -> PathBuf {
    let prefix = match page {
        Page::Account => "webview-account",
        Page::Guild => "webview-guild",
        _ => "webview",
    };
    profile.with_file_name(format!(
        "{prefix}-{}",
        numeric_uid(uid).unwrap_or("unbound")
    ))
}

struct Dashboard {
    runtime: Arc<Runtime>,
    page: Page,
    /// 每個頁面各自的捲動位置，切換頁面時不互相影響。
    scroll: [ScrollHandle; Page::ALL.len()],
    /// 剛複製到剪貼簿的兌換碼或角色 UID，用來顯示「已複製」。
    copied: Option<String>,
    /// 會員名片是否展開成完整內容。
    card_open: bool,
    /// 名片匯出的勾選項目與進度。
    export: member::Export,
    /// 已套用到視窗的背景；霧化玻璃或內嵌瀏覽器改變時才重新套用。
    background: Option<WindowBackgroundAppearance>,
    /// 依入口分開保留分頁，避免帳號登入與角色 ID 登入互相覆蓋。
    #[cfg(windows)]
    browsers: std::collections::BTreeMap<Page, crate::browser::Browser>,
    browser_error: Option<String>,
    #[cfg(windows)]
    _poll: Option<gpui_kit::Task<()>>,
    _appearance: Subscription,
}

fn tone(p: &Palette, tone: Tone) -> (Rgba, Rgba) {
    match tone {
        Tone::Good => (p.good, p.good_soft),
        Tone::Warn => (p.warn, p.warn_soft),
        Tone::Neutral => (p.muted, p.neutral_soft),
    }
}

fn dot(color: Rgba) -> Div {
    div().size_2().flex_shrink_0().rounded_full().bg(color)
}

fn chip(label: impl Into<SharedString>, fg: Rgba, bg: Rgba) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .text_xs()
        .bg(bg)
        .text_color(fg)
        .child(label.into())
}

fn card(p: &Palette, title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_xl()
        .shadow_sm()
        .bg(p.surface)
        .border_1()
        .border_color(p.border)
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(title),
        )
}

fn banner(text: String, fg: Rgba, bg: Rgba) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_2()
        .rounded_md()
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .child(div().flex_1().child(text))
}

/// 可用鍵盤聚焦的按鈕；停用時不接受點擊。
fn button(
    runtime: &Arc<Runtime>,
    p: &Palette,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    action: Action,
    primary: bool,
    enabled: bool,
) -> Stateful<Div> {
    let runtime = runtime.clone();
    pressable(p, id, label, primary, enabled, move |_, _, _| {
        runtime.act(action);
    })
}

/// 與 [`button`] 相同外觀，點擊時執行任意動作（複製、開網址）。
pub(crate) fn pressable(
    p: &Palette,
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    primary: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let label = label.into();
    let (fg, bg) = if primary {
        (p.on_accent, p.accent)
    } else {
        (p.accent, p.accent_soft)
    };
    let el = div()
        .id(id.clone())
        .role(Role::Button)
        .aria_label(label.clone())
        .accessibility_id(id)
        .px_4()
        .py_1p5()
        .rounded_md()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .bg(bg)
        .text_color(fg)
        .border_2()
        .border_color(gpui_kit::transparent_black())
        .child(label);
    if !enabled {
        return el.opacity(0.45);
    }
    let focus = p.text;
    el.focusable()
        .tab_stop(true)
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .focus(move |s| s.border_color(focus))
        .on_click(on_click)
}

fn update_text(state: &UpdateState) -> String {
    match state {
        UpdateState::Idle => "尚未檢查".into(),
        UpdateState::Checking => "檢查中…".into(),
        UpdateState::UpToDate => "已是最新版本".into(),
        UpdateState::Available(v) => format!("有新版本 v{v} 可安裝"),
        UpdateState::Installing(v) => format!("正在下載並安裝 v{v}…"),
        UpdateState::Failed(e) => e.clone(),
    }
}

impl Dashboard {
    /// 粉專兌換碼：上半部是目前狀態，下半部是說明與重新整理。
    fn code_card(&self, m: &Model, p: &Palette, cx: &mut Context<Self>) -> Div {
        let now = chrono::Utc::now().fixed_offset();
        // 複製與開啟貼文；過期後仍保留，但複製改為次要樣式。
        let actions = |value: String, link: String, valid: bool, cx: &mut Context<Self>| {
            let copied = self.copied.as_deref() == Some(value.as_str());
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(pressable(
                    p,
                    "copy-code",
                    "複製",
                    valid,
                    true,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                        this.copied = Some(value.clone());
                        cx.notify();
                    }),
                ))
                .when(!link.is_empty(), |d| {
                    d.child(pressable(
                        p,
                        "open-post",
                        "開啟貼文",
                        false,
                        true,
                        cx.listener(move |this, _, window, cx| this.open_page(&link, window, cx)),
                    ))
                })
                .when(copied, |d| {
                    d.child(div().text_sm().text_color(p.good).child("已複製"))
                })
        };
        let status = match &m.history.code {
            Some(code) if code.is_valid(now) => {
                let left = code.deadline() - now;
                let left = if left.num_hours() >= 1 {
                    format!("剩 {} 小時", left.num_hours())
                } else {
                    format!("剩 {} 分鐘", left.num_minutes().max(1))
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .font_family("Consolas")
                            .child(code.code.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.good)
                            .child(format!("可用到 {}（{left}）", code.last_minute())),
                    )
                    .child(actions(code.code.clone(), code.link.clone(), true, cx))
            }
            Some(code) => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_lg()
                        .font_family("Consolas")
                        .text_color(p.muted)
                        .child(code.code.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(p.warn)
                        .child(format!("已於 {} 過期", code.last_minute())),
                )
                .child(actions(code.code.clone(), code.link.clone(), false, cx)),
            None => div().text_sm().text_color(p.muted).child("還沒讀到兌換碼"),
        };
        let note = |text: &'static str| div().text_xs().text_color(p.muted).child(text);
        card(p, "本週兌換碼").child(status).child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pt_3()
                .border_t_1()
                .border_color(p.border)
                .child(note(
                    "每週三中午在官方粉專〈週三小確幸〉公布，只在當天有效，23:59 過期。",
                ))
                .child(note("週三 12:00 起每 5 分鐘自動偵測，讀到新碼就停止。"))
                .child(note("兌換方式：遊戲內右上角選單 → 設定 → 兌換獎勵。"))
                .child(div().pt_1().flex().child(button(
                    &self.runtime,
                    p,
                    "refresh-code",
                    "重新整理兌換碼",
                    Action::RefreshCode,
                    false,
                    true,
                ))),
        )
    }

    /// 第一次進入各網頁時建立內嵌瀏覽器，之後保留該入口的分頁。
    fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        #[cfg(windows)]
        if let Some(home) = page.home() {
            let account_uid = self.runtime.model().account.uid.clone();
            let uid = numeric_uid(account_uid.as_deref());
            let browser_matches = self
                .browsers
                .get(&page)
                .is_some_and(|browser| browser.uid() == uid);
            if !browser_matches {
                // 先釋放舊 WebContext，避免不同 UID 共用登入狀態或鎖定資料目錄。
                self.browsers.remove(&page);
                match crate::browser::Browser::new(
                    window,
                    webview_data(&self.runtime.paths.profile, page, uid),
                    uid,
                    home,
                    page == Page::Topup,
                    crate::browser::content(window, SIDEBAR),
                ) {
                    Ok(browser) => {
                        self.browsers.insert(page, browser);
                        self.browser_error = None;
                        // 移除被關閉的分頁、更新分頁標題。
                        self._poll = Some(cx.spawn_in(window, async move |this, cx| {
                            loop {
                                cx.background_executor()
                                    .timer(Duration::from_millis(150))
                                    .await;
                                let alive = this.update_in(cx, |this: &mut Dashboard, _, cx| {
                                    if this.browsers.get_mut(&this.page).is_some_and(|b| b.poll()) {
                                        cx.notify();
                                    }
                                });
                                if alive.is_err() {
                                    break;
                                }
                            }
                        }));
                    }
                    Err(e) => {
                        self.browser_error = Some(format!(
                            "無法啟動內嵌瀏覽器，請確認已安裝 Microsoft Edge WebView2 執行階段：{e:#}"
                        ));
                    }
                }
            }
        }
        #[cfg(not(windows))]
        let _ = window;
        cx.notify();
    }

    /// 在儲值中心的內嵌瀏覽器開新分頁顯示網頁。無法內嵌時（Linux，或 WebView2 無法啟動）
    /// 才交給系統瀏覽器。
    pub(super) fn open_page(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(windows)]
        {
            self.show(Page::Topup, window, cx);
            if let Some(browser) = self.browsers.get_mut(&Page::Topup) {
                // 官網活動頁先帶入綁定時保存的登入，開啟後就是登入狀態。
                let token = nsh_benefits_core::Site::ALL
                    .into_iter()
                    .find(|site| site.page() == url)
                    .and_then(|site| self.runtime.account_token(site));
                if let Some(token) = token
                    && let Err(e) = browser.sign_in(&token)
                {
                    eprintln!("無法帶入官網登入：{e}");
                }
                match browser.open(url) {
                    Ok(()) => return,
                    Err(e) => eprintln!("無法在內嵌瀏覽器開啟分頁：{e}"),
                }
            }
        }
        #[cfg(not(windows))]
        let _ = window;
        cx.open_url(url);
    }

    /// 無法內嵌時由使用者選擇是否改用系統瀏覽器。
    // ponytail: Linux 的 WebKitGTK 需要 GTK 事件迴圈，與 GPUI 不相容；先沿用系統瀏覽器。
    fn browser_page(&self, p: &Palette, url: &'static str) -> Div {
        card(p, self.page.label())
            .when_some(self.browser_error.clone(), |d, e| {
                d.child(div().text_sm().text_color(p.warn).child(e))
            })
            .child(
                div()
                    .text_sm()
                    .text_color(p.muted)
                    .child("目前無法內嵌此網頁。"),
            )
            .child(div().flex().child(pressable(
                p,
                "topup-system",
                "以系統瀏覽器開啟",
                true,
                true,
                move |_, _, cx| cx.open_url(url),
            )))
    }

    /// 儲值中心捷徑；付款由使用者在網頁自行完成。
    fn topup_card(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .text_xs()
                    .text_color(p.muted)
                    .child("綁鑿禮包　週三 08:00 至週六 04:59"),
            )
            .child(pressable(
                p,
                "open-topup",
                Page::Account.label(),
                false,
                true,
                cx.listener(|this, _, window, cx| this.show(Page::Account, window, cx)),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child("請選「帳號」登入。Google 可能限制內嵌登入，付款前請確認角色。"),
            )
    }

    fn overview(&self, m: &Model, p: &Palette, cx: &mut Context<Self>) -> Div {
        let r = &self.runtime;
        let (status, status_tone) = m.status();
        let (fg, bg) = tone(p, status_tone);
        let bound = m.account.sites.iter().any(|(_, saved)| *saved);
        let schedule = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(chip(status, fg, bg))
            .child(div().flex_1().text_sm().text_color(p.muted).child(format!(
                "下次：{}（台北時間）　上次：{}",
                m.next_label(),
                m.result()
            )))
            .child(button(r, p, "run", "立即執行", Action::Run, true, !m.busy))
            .child(button(
                r,
                p,
                "bind",
                "重新綁定",
                Action::Bind,
                false,
                !m.busy && !m.binding,
            ));
        let now = chrono::Utc::now().fixed_offset();
        let today = card(p, "今日任務").children(m.ordered_tasks().into_iter().map(|task| {
            let job = task.job;
            let name = job.name();
            let (label, state_tone) = m.task_state(task);
            let (fg, bg) = tone(p, state_tone);
            let open = job.window_state(now) == WindowState::Active;
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pt_3()
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.muted)
                                .child(task.time.format("%H:%M").to_string()),
                        )
                        .child(chip(label, fg, bg))
                        .child(
                            button(
                                r,
                                p,
                                format!("run-{}", job.key()),
                                "執行",
                                Action::RunJob(job),
                                false,
                                open && !m.busy,
                            )
                            .aria_label(format!("立即執行{name}")),
                        ),
                )
                .children(m.task_summary(job).iter().map(|row| {
                    let text = if row.title == name {
                        row.detail.clone()
                    } else {
                        format!("{}：{}", row.title, row.detail)
                    };
                    div().text_xs().text_color(p.muted).child(text)
                }))
        }));

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.member_section(m, p, cx))
            .when(bound, |d| d.child(schedule))
            .map(|d| match &m.update {
                UpdateState::Available(v) => d.child(
                    banner(format!("有新版本 v{v}"), p.accent, p.accent_soft).child(button(
                        r,
                        p,
                        "install-banner",
                        "立即更新",
                        Action::InstallUpdate,
                        true,
                        !m.busy,
                    )),
                ),
                UpdateState::Installing(v) => {
                    d.child(banner(format!("正在更新到 v{v}…"), p.accent, p.accent_soft))
                }
                _ => d,
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_4()
                    .items_start()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(300.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(today),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(260.))
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(self.code_card(m, p, cx))
                            .child(self.topup_card(p, cx)),
                    ),
            )
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let runtime = self.runtime.clone();
        let m = runtime.model();
        let glass = m.settings.glass;
        if self.page == Page::Guild && !m.show_kk_site() {
            self.page = Page::Overview;
        }
        #[cfg(windows)]
        let embedded = {
            let uid = numeric_uid(m.account.uid.as_deref());
            self.browsers.retain(|page, browser| {
                browser.uid() == uid && (*page != Page::Guild || m.show_kk_site())
            });
            self.browsers.contains_key(&self.page)
        };
        #[cfg(not(windows))]
        let embedded = false;
        // GPUI 的畫面疊在 WebView 子視窗之上；不透明背景會蓋住網頁，顯示內嵌瀏覽器時改用透明背景。
        let background = if glass {
            WindowBackgroundAppearance::Blurred
        } else if embedded {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Opaque
        };
        if self.background != Some(background) {
            window.set_background_appearance(background);
            self.background = Some(background);
        }
        #[cfg(windows)]
        for (page, browser) in &mut self.browsers {
            browser.sync(crate::browser::content(window, SIDEBAR), *page == self.page);
        }
        let p = Palette::new(
            m.settings.theme,
            m.effective_accent(),
            window.appearance(),
            glass,
        );
        let page = match self.page {
            Page::Overview => self.overview(&m, &p, cx),
            Page::Topup | Page::Account | Page::Guild => {
                self.browser_page(&p, self.page.home().expect("網頁入口"))
            }
            Page::Log => Self::log(&m, &p),
            Page::Settings => self.settings(&m, &p, window, cx),
        };
        let sidebar = self.sidebar(&m, &p, cx);
        let scroll = &self.scroll[self.page as usize];
        #[cfg(windows)]
        let bar = self
            .browsers
            .get(&self.page)
            .map(|browser| div().bg(p.bg).child(browser.bar(&p)));
        #[cfg(not(windows))]
        let bar: Option<Div> = None;
        let root = div()
            .flex()
            .size_full()
            .font_family(FONT)
            .text_color(p.text)
            .when(!embedded, |d| d.bg(p.bg))
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .when(embedded, |d| d.bg(p.bg))
                    .child(sidebar),
            );
        // 內嵌瀏覽器：右側只畫分頁列，其餘留給 WebView。
        if let Some(bar) = bar {
            return root.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(bar),
            );
        }
        root.child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    div()
                        .id(("content", self.page as usize))
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_4()
                                .p_6()
                                .child(
                                    div()
                                        .text_xl()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(self.page.label()),
                                )
                                .when(!m.notice.is_empty(), |d| {
                                    d.child(banner(m.notice.clone(), p.warn, p.warn_soft))
                                })
                                .child(page),
                        ),
                )
                .child(
                    Scrollbar::vertical(scroll)
                        .mode(ScrollbarMode::Always)
                        .styles(|s| {
                            s.thumb(|t| t.bg(p.muted).radius(px(3.)))
                                .thumb_hover(|t| t.bg(p.accent).radius(px(4.)))
                                .thumb_active(|t| t.bg(p.accent).radius(px(4.)))
                        }),
                ),
        )
    }
}

/// 主視窗；從系統匣重新開啟時用它找回已開啟的視窗。
struct MainWindow(AnyWindowHandle);
impl Global for MainWindow {}

fn open(runtime: &Arc<Runtime>, cx: &mut App) -> Result<()> {
    if let Some(&MainWindow(handle)) = cx.try_global::<MainWindow>()
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return Ok(());
    }
    let (handle, _) = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                // 儲值頁的版面約需 920 寬，加上左側欄。
                size(px(1120.), px(760.)),
                cx,
            ))),
            window_min_size: Some(size(px(640.), px(480.))),
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        cx,
        |window, cx| {
            cx.new(|cx| Dashboard {
                runtime: runtime.clone(),
                page: Page::Overview,
                scroll: Default::default(),
                copied: None,
                card_open: false,
                export: Default::default(),
                background: None,
                #[cfg(windows)]
                browsers: Default::default(),
                browser_error: None,
                #[cfg(windows)]
                _poll: None,
                _appearance: cx.observe_window_appearance(window, |_, _, cx| cx.notify()),
            })
        },
    )?;
    cx.set_global(MainWindow(handle));
    Ok(())
}

fn start(runtime: Arc<Runtime>, cx: &mut App) -> Result<()> {
    let menu = Menu::new();
    let show = MenuItem::new("開啟視窗", true, None);
    let run = MenuItem::new("立即執行", true, None);
    let pause = MenuItem::new("暫停排程", true, None);
    let exit = MenuItem::new("結束", true, None);
    menu.append_items(&[&show, &run, &pause, &exit])?;
    let icon = Icon::from_rgba(include_bytes!("../assets/icon.rgba").to_vec(), 32, 32)?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_tooltip(TITLE)
        .build()?;
    open(&runtime, cx)?;
    cx.spawn(async move |cx| {
        let mut revision = None;
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(160))
                .await;

            for event in MenuEvent::receiver().try_iter() {
                if event.id == *exit.id() {
                    runtime.stop();
                    cx.update(|cx| cx.quit());
                    return;
                }
                if event.id == *show.id() {
                    if let Err(e) = cx.update(|cx| open(&runtime, cx)) {
                        let mut m = runtime.model();
                        m.notice = format!("無法開啟視窗：{e}");
                        m.revision += 1;
                    }
                } else if event.id == *run.id() {
                    runtime.act(Action::Run);
                } else if event.id == *pause.id() {
                    runtime.act(Action::Pause);
                }
            }
            let m = runtime.model();
            if m.exit {
                // 新版本已啟動，正在等待單一實例鎖。
                drop(m);
                runtime.stop();
                cx.update(|cx| cx.quit());
                return;
            }
            if revision != Some(m.revision) {
                revision = Some(m.revision);
                pause.set_text(if m.settings.paused {
                    "恢復排程"
                } else {
                    "暫停排程"
                });
                run.set_enabled(!m.busy);
                let tip = if m.notice.is_empty() {
                    m.status().0
                } else {
                    m.notice.clone()
                };
                drop(m);
                if let Err(e) = tray.set_tooltip(Some(format!(
                    "{TITLE}　{}",
                    tip.chars().take(50).collect::<String>()
                ))) {
                    eprintln!("無法更新匣提示：{e}");
                }
                cx.update(|cx| cx.refresh_windows());
            }
        }
    })
    .detach();
    Ok(())
}

pub(crate) fn run(runtime: Arc<Runtime>) -> Result<()> {
    #[cfg(target_os = "linux")]
    let app = gpui_kit::platform::linux(gpui_kit::WindowingModes::X11);
    #[cfg(windows)]
    let app = gpui_kit::application();
    let error = std::rc::Rc::new(std::cell::RefCell::new(None));
    let startup_error = error.clone();
    let worker_runtime = runtime.clone();
    let shutdown = runtime.clone();
    // 只有視窗與匣都成功建立才開始每日工作。
    let handle = std::rc::Rc::new(std::cell::RefCell::new(None));
    let running = handle.clone();
    app.with_quit_mode(QuitMode::Explicit).run(move |cx| {
        gpui_kit::init(cx);
        if let Err(e) = start(runtime, cx) {
            startup_error.replace(Some(e));
            cx.quit();
            return;
        }
        running.replace(Some(std::thread::spawn(move || worker_runtime.work())));
    });
    shutdown.stop();
    if let Some(worker) = handle.take() {
        worker
            .join()
            .map_err(|_| anyhow::anyhow!("排程執行緒異常結束"))?;
    }
    error.take().map_or(Ok(()), Err)
}

struct ErrorMessage(String);
impl Render for ErrorMessage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p_4().child(self.0.clone())
    }
}
pub(crate) fn show_error(message: String) {
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        if gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| ErrorMessage(message))
        })
        .is_err()
        {
            cx.quit();
        }
    });
}

#[cfg(test)]
mod topup_browser_tests {
    use super::{Page, webview_data};
    use std::path::Path;

    #[test]
    fn manual_login_and_guild_are_isolated_from_uid_login() {
        let profile = Path::new("profile/session.json");
        let data = |page| webview_data(profile, page, Some("123"));
        assert_ne!(data(Page::Account), data(Page::Topup));
        assert_ne!(data(Page::Guild), data(Page::Account));
        assert_ne!(data(Page::Guild), data(Page::Topup));
        assert_ne!(
            data(Page::Account),
            webview_data(profile, Page::Account, Some("456"))
        );
        assert_eq!(Page::Account.home(), Page::Topup.home());
        assert_eq!(
            Page::Guild.home(),
            Some("https://kk-community.seesomething842.chatgpt.site/")
        );
    }

    #[test]
    fn webview_data_is_isolated_by_ascii_numeric_uid() {
        let profile = Path::new("profile/session.json");
        assert_eq!(
            webview_data(profile, Page::Topup, Some("123456")),
            Path::new("profile/webview-123456")
        );
        assert_ne!(
            webview_data(profile, Page::Topup, Some("123456")),
            webview_data(profile, Page::Topup, Some("654321"))
        );
        assert_eq!(
            webview_data(profile, Page::Topup, Some("../outside")),
            Path::new("profile/webview-unbound")
        );
        assert_eq!(
            webview_data(profile, Page::Topup, Some("１２３")),
            Path::new("profile/webview-unbound")
        );
    }
}
