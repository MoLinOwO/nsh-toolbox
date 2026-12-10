//! 主視窗：左側導覽（總覽／紀錄／設定）、可自訂主題，以及原生系統匣選單。
use crate::{
    codes,
    runtime::{Action, Model, Runtime, UpdateState},
    schedule::Job,
    summary::Tone,
    theme::{Accent, Palette, ThemeMode},
    updater,
};
use anyhow::Result;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, ClickEvent, ClipboardItem, Context, Div, FontWeight,
    Global, IntoElement, ObjectFit, QuitMode, Render, Rgba, Role, ScrollHandle, SharedString,
    Stateful, Subscription, TitlebarOptions, Toggled, Window, WindowBackgroundAppearance,
    WindowBounds, WindowOptions,
    base::{Scrollbar, ScrollbarMode},
    div, img, linear_color_stop, linear_gradient,
    prelude::*,
    px, size,
};
use nsh_benefits_core::WindowState;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Topup,
    Log,
    Settings,
}

impl Page {
    const ALL: [Self; 4] = [Self::Overview, Self::Topup, Self::Log, Self::Settings];
    fn label(self) -> &'static str {
        match self {
            Self::Overview => "總覽",
            Self::Topup => "儲值中心",
            Self::Log => "紀錄",
            Self::Settings => "設定",
        }
    }
    fn id(self) -> &'static str {
        match self {
            Self::Overview => "nav-overview",
            Self::Topup => "nav-topup",
            Self::Log => "nav-log",
            Self::Settings => "nav-settings",
        }
    }
}

/// 左側欄寬度；內嵌瀏覽器貼在它右邊。
const SIDEBAR: f32 = 196.;

struct Dashboard {
    runtime: Arc<Runtime>,
    page: Page,
    /// 每個頁面各自的捲動位置，切換頁面時不互相影響。
    scroll: [ScrollHandle; 4],
    /// 剛複製到剪貼簿的兌換碼，用來顯示「已複製」。
    copied: Option<String>,
    /// 已套用到視窗的背景；霧化玻璃或內嵌瀏覽器改變時才重新套用。
    background: Option<WindowBackgroundAppearance>,
    /// 儲值中心的內嵌瀏覽器，第一次進入該頁時建立。
    #[cfg(windows)]
    browser: Option<crate::browser::Browser>,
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

/// 一整列可點的開關：左側說明，右側滑塊。
fn switch(
    runtime: &Arc<Runtime>,
    p: &Palette,
    id: impl Into<SharedString>,
    label: &'static str,
    hint: &'static str,
    on: bool,
    action: Action,
) -> Stateful<Div> {
    let id = id.into();
    let runtime = runtime.clone();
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
        .aria_label(label)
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
        .on_click(move |_, _, _| runtime.act(action))
        .child(
            div()
                .flex()
                .flex_col()
                .child(div().text_sm().child(label))
                .child(div().text_xs().text_color(p.muted).child(hint)),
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

/// 加減器名稱的位置：標題放在前面，或單位放在數字後面（例如「00 時」）。
#[derive(Clone, Copy)]
enum Label {
    Before(&'static str),
    After(&'static str),
}

fn stepper(
    runtime: &Arc<Runtime>,
    p: &Palette,
    site: &'static str,
    label: Label,
    value: String,
    key: &str,
    actions: [Action; 2],
) -> Div {
    let (Label::Before(name) | Label::After(name)) = label;
    let small = |id: SharedString, sign: &'static str, action: Action| {
        let runtime = runtime.clone();
        let focus = p.accent;
        div()
            .id(id.clone())
            .role(Role::Button)
            .aria_label(format!(
                "{site}{name}{}",
                if sign == "−" { "減少" } else { "增加" }
            ))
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
            .on_click(move |_, _, _| runtime.act(action))
            .child(sign)
    };
    let text = || div().text_xs().text_color(p.muted).child(name);
    div()
        .flex()
        .items_center()
        .gap_2()
        .when(matches!(label, Label::Before(_)), |d| {
            d.child(text().min_w(px(28.)))
        })
        .child(small(format!("{key}-down").into(), "−", actions[0]))
        .child(
            div()
                .w(px(44.))
                .flex()
                .justify_center()
                .text_xl()
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
        .child(small(format!("{key}-up").into(), "+", actions[1]))
        .when(matches!(label, Label::After(_)), |d| d.child(text()))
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
    fn sidebar(&self, m: &Model, p: &Palette, cx: &mut Context<Self>) -> Div {
        let (status, status_tone) = m.status();
        let nav = Page::ALL.map(|page| {
            let selected = page == self.page;
            let focus = p.accent;
            let hover = p.hover;
            div()
                .id(page.id())
                .role(Role::Tab)
                .aria_label(page.label())
                .aria_selected(selected)
                .accessibility_id(page.id())
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded_md()
                .text_sm()
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus(move |s| s.border_color(focus))
                .map(|d| {
                    if selected {
                        d.bg(p.accent_soft)
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    } else {
                        d.text_color(p.muted).hover(move |s| s.bg(hover))
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| this.show(page, window, cx)))
                .child(
                    div()
                        .w(px(3.))
                        .h(px(14.))
                        .rounded_full()
                        .when(selected, |d| d.bg(p.accent)),
                )
                .child(page.label())
        });
        // 流派人物圖墊在側欄底部，狀態卡疊在人物下半身上。上緣的淡出做在圖檔的透明度裡：
        // 側欄在霧化玻璃下是半透明的，再疊一層同色漸層會變成另一種深淺，露出方框。
        let art = m.settings.accent.art().map(|art| {
            div()
                .absolute()
                .bottom_0()
                .left(px(-34.))
                .w(px(264.))
                .h(px(352.))
                .child(
                    img(art)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .aria_label(format!("{}人物圖", m.settings.accent.label())),
                )
        });
        div()
            .relative()
            .overflow_hidden()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(SIDEBAR))
            .h_full()
            .p_3()
            .gap_1()
            .bg(p.sidebar)
            .border_r_1()
            .border_color(p.border)
            .children(art)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .pt_2()
                    .pb_4()
                    .child(
                        div()
                            .size_8()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .bg(p.accent_soft)
                            .child(img(m.settings.accent.icon()).size(px(24.))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(TITLE),
                            )
                            .child(div().text_xs().text_color(p.muted).child("台服每日福利")),
                    ),
            )
            .children(nav)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded_md()
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .child(dot(tone(p, status_tone).0))
                            .child(status),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("下次　{}", m.next_label())),
                    ),
            )
            .child(
                div()
                    .px_2()
                    .pt_2()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("v{}", updater::current_version())),
            )
    }

    /// 粉專兌換碼：上半部是目前狀態，下半部是說明與重新整理。
    fn code_card(&self, m: &Model, p: &Palette, cx: &mut Context<Self>) -> Div {
        let now = chrono::Utc::now().fixed_offset();
        let status = match &m.history.code {
            Some(code) if code.is_valid(now) => {
                let value = code.code.clone();
                let copied = self.copied.as_deref() == Some(value.as_str());
                let link = code.link.clone();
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
                            .child(value.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(p.good)
                            .child(format!("可用到 {}（{left}）", code.last_minute())),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(pressable(
                                p,
                                "copy-code",
                                "複製",
                                true,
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
                                    move |_, _, cx| cx.open_url(&link),
                                ))
                            })
                            .when(copied, |d| {
                                d.child(div().text_sm().text_color(p.good).child("已複製"))
                            }),
                    )
            }
            Some(code) => div()
                .flex()
                .flex_col()
                .gap_1()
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
                ),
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

    /// 切換頁面；第一次進入儲值中心時建立內嵌瀏覽器。
    fn show(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        #[cfg(windows)]
        if page == Page::Topup && self.browser.is_none() {
            let uid = self.runtime.model().account.uid.clone();
            match crate::browser::Browser::new(
                window,
                self.runtime.paths.profile.with_file_name("webview"),
                uid.as_deref(),
                crate::browser::content(window, SIDEBAR),
            ) {
                Ok(browser) => {
                    self.browser = Some(browser);
                    self.browser_error = None;
                    // 移除被關閉的分頁、更新分頁標題。
                    self._poll = Some(cx.spawn_in(window, async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(150))
                                .await;
                            let alive = this.update_in(cx, |this: &mut Dashboard, _, cx| {
                                if this.browser.as_mut().is_some_and(|b| b.poll()) {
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
        #[cfg(not(windows))]
        let _ = window;
        cx.notify();
    }

    /// 儲值中心頁無法內嵌時的替代內容：改用系統瀏覽器開啟。
    // ponytail: Linux 的 WebKitGTK 需要 GTK 事件迴圈，與 GPUI 不相容；先沿用系統瀏覽器。
    fn topup_page(&self, p: &Palette) -> Div {
        card(p, "儲值中心")
            .when_some(self.browser_error.clone(), |d, e| {
                d.child(div().text_sm().text_color(p.warn).child(e))
            })
            .child(
                div()
                    .text_sm()
                    .text_color(p.muted)
                    .child("儲值與購買需要你自己在網頁上操作，程式不會代為付款。"),
            )
            .child(div().flex().child(pressable(
                p,
                "topup-system",
                "以系統瀏覽器開啟",
                true,
                true,
                |_, _, cx| cx.open_url(codes::TOPUP),
            )))
    }

    /// 儲值中心捷徑；付款由使用者在網頁自行完成。
    fn topup_card(&self, p: &Palette, cx: &mut Context<Self>) -> Div {
        card(p, "儲值中心")
            .child(
                div()
                    .text_sm()
                    .text_color(p.muted)
                    .child("綁鑿禮包每週三 08:00 至週六 04:59 限量販售。"),
            )
            .child(div().flex().child(pressable(
                p,
                "open-topup",
                "開啟儲值中心",
                false,
                true,
                cx.listener(|this, _, window, cx| this.show(Page::Topup, window, cx)),
            )))
    }

    fn overview(&self, m: &Model, p: &Palette, cx: &mut Context<Self>) -> Div {
        let r = &self.runtime;
        let (status, status_tone) = m.status();
        let (fg, bg) = tone(p, status_tone);
        let hero = div()
            .relative()
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .rounded_xl()
            .shadow_md()
            .bg(linear_gradient(
                120.,
                linear_color_stop(
                    Rgba {
                        a: 0.24,
                        ..p.accent
                    },
                    0.,
                ),
                linear_color_stop(
                    Rgba {
                        a: 0.04,
                        ..p.secondary
                    },
                    1.,
                ),
            ))
            .border_1()
            .border_color(p.border)
            .child(
                img(m.settings.accent.icon())
                    .absolute()
                    .top_4()
                    .right_5()
                    .size(px(96.))
                    .opacity(0.18),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size_10()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(bg)
                            .child(div().size_3().rounded_full().bg(fg)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(status),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(p.muted)
                                    .child(format!("下次執行 {}（台北時間）", m.next_label())),
                            ),
                    ),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(p.muted)
                    .child(format!("上次執行　{}", m.result())),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button(r, p, "run", "立即執行", Action::Run, true, !m.busy))
                    .child(button(
                        r,
                        p,
                        "bind",
                        "綁定／重新綁定",
                        Action::Bind,
                        false,
                        !m.busy,
                    )),
            );

        let a = &m.account;
        let now = chrono::Utc::now();
        let account = card(p, "帳號")
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(a.role.clone().unwrap_or_else(|| "尚未綁定角色".into())),
            )
            .when_some(a.uid.clone(), |d, uid| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(p.muted)
                        .child(format!("角色 UID　{uid}")),
                )
            })
            .when_some(a.server.clone(), |d, server| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(p.muted)
                        .child(format!("伺服器　{server}")),
                )
            })
            .when_some(a.expires, |d, expires| {
                let days = (expires.with_timezone(&chrono::Utc) - now).num_days();
                let left = if days < 0 {
                    "已過期".to_owned()
                } else {
                    format!("剩 {days} 天")
                };
                d.child(
                    div()
                        .text_sm()
                        .text_color(if days < 3 { p.warn } else { p.muted })
                        .child(format!(
                            "憑證到期　{}（{left}）",
                            expires.format("%m-%d %H:%M")
                        )),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(a.sites.iter().map(|(name, saved)| {
                        if *saved {
                            chip(format!("✓ {name}"), p.good, p.good_soft)
                        } else {
                            chip(format!("未綁定 {name}"), p.muted, p.neutral_soft)
                        }
                    })),
            )
            .when_some(a.error.clone(), |d, e| {
                d.child(div().text_sm().text_color(p.warn).child(e))
            });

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
            .child(hero)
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
                            .child(self.topup_card(p, cx))
                            .child(account),
                    ),
            )
    }

    fn log(m: &Model, p: &Palette) -> Div {
        card(p, "執行紀錄（最新在上）").map(|d| {
            if m.lines.is_empty() {
                d.child(div().text_sm().text_color(p.muted).child("尚無紀錄"))
            } else {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .children(m.lines.iter().rev().map(|line| {
                            div()
                                .py_1()
                                .border_b_1()
                                .border_color(p.border)
                                .text_sm()
                                .child(line.clone())
                        })),
                )
            }
        })
    }

    fn settings(&self, m: &Model, p: &Palette) -> Div {
        let r = &self.runtime;
        let s = &m.settings;
        let schedule = card(p, "排程")
            .child(switch(
                r,
                p,
                "schedule",
                "啟用每日排程",
                "總開關；關閉後只在按「執行」時處理",
                !s.paused,
                Action::Pause,
            ))
            .children(m.ordered_tasks().into_iter().map(|task| {
                let job = task.job;
                let name = job.name();
                let key = job.key();
                let hint = match job {
                    Job::Vip => "會員中心簽到與福利，每天台北時間",
                    Job::Official => "週三小確幸簽到，每天台北時間",
                    Job::Anniversary2026 => "活動獎勵與每日抽獎（張數 1～5），每天台北時間",
                    Job::Discord => {
                        "用專用瀏覽器按「小寒」的簽到按鈕；需先登入 Discord，違反 Discord 規則可能被限制帳號"
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(p.border)
                    .child(switch(
                        r,
                        p,
                        format!("task-{key}"),
                        name,
                        hint,
                        task.enabled,
                        Action::Toggle(job),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_6()
                            .pl_2()
                            .child(stepper(
                                r,
                                p,
                                name,
                                Label::After("時"),
                                task.time.format("%H").to_string(),
                                &format!("{key}-hour"),
                                [Action::HourDown(job), Action::HourUp(job)],
                            ))
                            .child(stepper(
                                r,
                                p,
                                name,
                                Label::After("分"),
                                task.time.format("%M").to_string(),
                                &format!("{key}-minute"),
                                [Action::MinuteDown(job), Action::MinuteUp(job)],
                            ))
                            .when(job == Job::Anniversary2026, |d| {
                                d.child(stepper(
                                    r,
                                    p,
                                    name,
                                    Label::Before("抽獎張數"),
                                    s.tickets.to_string(),
                                    "lottery-tickets",
                                    [Action::TicketsDown, Action::TicketsUp],
                                ))
                            })
                            .when(job == Job::Discord, |d| {
                                d.child(button(
                                    r,
                                    p,
                                    "discord-login",
                                    "登入 Discord",
                                    Action::DiscordLogin,
                                    false,
                                    !m.busy,
                                ))
                            }),
                    )
            }))
            .child(
                div()
                    .pt_3()
                    .border_t_1()
                    .border_color(p.border)
                    .child(switch(
                        r,
                        p,
                        "autostart",
                        "開機自動啟動",
                        "登入後在系統匣背景執行",
                        s.autostart,
                        Action::Autostart,
                    )),
            );

        let modes = ThemeMode::ALL.map(|mode| {
            let selected = s.theme == mode;
            let runtime = r.clone();
            let id: &'static str = match mode {
                ThemeMode::System => "theme-system",
                ThemeMode::Light => "theme-light",
                ThemeMode::Dark => "theme-dark",
            };
            let focus = p.accent;
            let hover = p.hover;
            div()
                .id(id)
                .role(Role::RadioButton)
                .aria_label(mode.label())
                .aria_selected(selected)
                .accessibility_id(id)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .flex_1()
                .flex()
                .justify_center()
                .py_1()
                .rounded_md()
                .text_sm()
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus(move |st| st.border_color(focus))
                .map(|d| {
                    if selected {
                        d.bg(p.surface)
                            .text_color(p.accent)
                            .font_weight(FontWeight::SEMIBOLD)
                    } else {
                        d.text_color(p.muted).hover(move |st| st.bg(hover))
                    }
                })
                .on_click(move |_, _, _| runtime.act(Action::Theme(mode)))
                .child(mode.label())
        });
        let swatch = |accent: Accent| {
            let selected = s.accent == accent;
            let runtime = r.clone();
            let id = SharedString::from(format!("accent-{}", accent.key()));
            let focus = p.accent;
            div()
                .id(id.clone())
                .role(Role::RadioButton)
                .aria_label(accent.label())
                .aria_selected(selected)
                .accessibility_id(id)
                .focusable()
                .tab_stop(true)
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .w(px(60.))
                .p_1()
                .rounded_lg()
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .focus(move |st| st.border_color(focus))
                .when(selected, |d| d.bg(p.accent_soft))
                .on_click(move |_, _, _| runtime.act(Action::Accent(accent)))
                .child(
                    div()
                        .size_10()
                        .rounded_full()
                        .border_2()
                        .border_color(if selected { p.text } else { p.border })
                        .bg(linear_gradient(
                            135.,
                            linear_color_stop(p.swatch(accent), 0.),
                            linear_color_stop(Palette::swatch_secondary(accent), 1.),
                        ))
                        .p(px(3.))
                        .child(
                            div()
                                .size_full()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(if p.dark { p.neutral_soft } else { p.surface })
                                .child(img(accent.icon()).size(px(24.))),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(if selected { p.text } else { p.muted })
                        .child(accent.label()),
                )
        };
        let appearance = card(p, "外觀")
            .child(switch(
                r,
                p,
                "glass",
                "霧化玻璃",
                "視窗背景半透明並模糊桌面；不支援的系統會顯示一般背景",
                s.glass,
                Action::Glass,
            ))
            .child(div().text_sm().child("明暗模式"))
            .child(
                div()
                    .flex()
                    .gap_1()
                    .p_1()
                    .rounded_lg()
                    .bg(p.neutral_soft)
                    .max_w(px(360.))
                    .children(modes),
            )
            .child(div().text_sm().child("流派主題"))
            .child(button(
                r,
                p,
                "update-themes",
                "更新流派主題",
                Action::UpdateThemes,
                false,
                !m.busy,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(Accent::all().map(swatch)),
            );

        let working = matches!(m.update, UpdateState::Checking | UpdateState::Installing(_));
        let update = card(p, "更新")
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .child(format!("目前版本 v{}", updater::current_version())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(update_text(&m.update)),
                    ),
            )
            .child(switch(
                r,
                p,
                "auto-update",
                "自動更新",
                "每天檢查 GitHub 新版本，驗證 SHA-256 後自動安裝並重新啟動",
                s.auto_update,
                Action::AutoUpdate,
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(button(
                        r,
                        p,
                        "check-update",
                        "檢查更新",
                        Action::CheckUpdate,
                        false,
                        !working && !m.busy,
                    ))
                    .when(matches!(m.update, UpdateState::Available(_)), |d| {
                        d.child(button(
                            r,
                            p,
                            "install-update",
                            "立即更新",
                            Action::InstallUpdate,
                            true,
                            !m.busy,
                        ))
                    }),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(schedule)
            .child(appearance)
            .child(update)
    }
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let runtime = self.runtime.clone();
        let m = runtime.model();
        let glass = m.settings.glass;
        #[cfg(windows)]
        let embedded = self.page == Page::Topup && self.browser.is_some();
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
        if let Some(browser) = &mut self.browser {
            browser.sync(crate::browser::content(window, SIDEBAR), embedded);
        }
        let p = Palette::new(
            m.settings.theme,
            m.settings.accent,
            window.appearance(),
            glass,
        );
        let page = match self.page {
            Page::Overview => self.overview(&m, &p, cx),
            Page::Topup => self.topup_page(&p),
            Page::Log => Self::log(&m, &p),
            Page::Settings => self.settings(&m, &p),
        };
        let sidebar = self.sidebar(&m, &p, cx);
        let scroll = &self.scroll[self.page as usize];
        #[cfg(windows)]
        let bar = self
            .browser
            .as_ref()
            .filter(|_| embedded)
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
            return root.child(div().flex_1().h_full().flex().flex_col().child(bar));
        }
        root.child(
            div()
                .relative()
                .flex_1()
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
                background: None,
                #[cfg(windows)]
                browser: None,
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
