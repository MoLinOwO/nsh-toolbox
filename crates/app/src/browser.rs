//! 主視窗的內嵌瀏覽器（Windows WebView2）。
//! WebView 是主視窗的子視窗，疊在頁面內容區；分頁列由 GPUI 繪製。
//! 網頁要求開新視窗時改開成新分頁，並沿用原頁的 WebView2 環境，
//! 所以登入 SDK 這類依賴 window.opener 的流程照常運作。
//! 僅角色 ID 儲值入口會注入自動登入腳本。
use crate::theme::Palette;
use anyhow::{Result, bail};
use gpui_kit::{
    App, ClickEvent, Div, ElementId, FontWeight, Role, ScrollHandle, SharedString, Stateful,
    Window, div, point, prelude::*, px,
};
use nsh_benefits_core::ACCOUNT_COOKIE;
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    num::NonZeroIsize,
    path::PathBuf,
    rc::{Rc, Weak},
};
use wry::{
    NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
    dpi::{LogicalPosition, LogicalSize},
};

/// 分頁列高度（邏輯像素）；網頁畫面放在分頁列下方。
pub(crate) const BAR: f32 = 44.;
/// 儲值頁的版面寬度；內容區較窄時等比縮小網頁，不出現水平捲軸。
// ponytail: 寬度固定取自 2026-12 的儲值頁；網站改版時需更新。
const PAGE_WIDTH: f64 = 1200.;

struct Tab {
    id: u64,
    view: WebView,
    title: Rc<RefCell<String>>,
}

#[derive(Default)]
struct Tabs {
    list: Vec<Tab>,
    active: usize,
    bounds: Rect,
    next: u64,
    /// 使用者按下關閉的分頁，下次輪詢時移除。
    closed: Vec<u64>,
    /// 分頁或標題有變動，需要重繪分頁列。
    changed: bool,
    /// 目前分頁要捲進分頁列的可見範圍（新增、選取或關閉分頁之後）。
    reveal: bool,
    /// 每個分頁載入時注入的自動登入腳本；尚未綁定角色時沒有。
    login: Option<String>,
}

type Shared = Rc<RefCell<Tabs>>;

/// 主視窗的 HWND；網頁要求開新視窗時，用它在同一個視窗內建立分頁。
#[derive(Clone, Copy)]
struct Parent(NonZeroIsize);

impl HasWindowHandle for Parent {
    #[allow(unsafe_code)]
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
        // SAFETY: Parent 只存在於 Browser 與其分頁的事件處理器；分頁（WebView）隨 Browser
        // 在主視窗關閉時一起釋放，所以建立分頁時這個 HWND 一定仍然有效。
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

fn parent_of(window: &Window) -> Result<Parent> {
    match HasWindowHandle::window_handle(window)?.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(Parent(handle.hwnd)),
        _ => bail!("內嵌瀏覽器只支援 Windows 視窗"),
    }
}

/// 網頁畫面的位置：左側欄與分頁列以外的區域。
pub(crate) fn content(window: &Window, left: f32) -> Rect {
    let size = window.viewport_size();
    let (width, height) = (f32::from(size.width), f32::from(size.height));
    Rect {
        position: LogicalPosition::new(left, BAR).into(),
        size: LogicalSize::new((width - left).max(0.), (height - BAR).max(0.)).into(),
    }
}

/// 儲值頁的自動登入：切到「角色ID登入」、填入 UID、勾選同意書並按登入。
/// 已登入時不動作；同一個分頁只嘗試一次，使用者登出後不會再自動登入。
fn auto_login(uid: &str) -> String {
    include_str!("topup_login.js")
        .replace("__BOUND_UID__", &serde_json::Value::from(uid).to_string())
}

/// 事件處理器在 WebView2 的訊息迴圈執行；分頁狀態正被使用時略過這次更新。
fn touch(tabs: &Weak<RefCell<Tabs>>, f: impl FnOnce(&mut Tabs)) {
    if let Some(tabs) = tabs.upgrade()
        && let Ok(mut tabs) = tabs.try_borrow_mut()
    {
        f(&mut tabs);
    }
}

/// 建立分頁並切換過去，回傳可交給網頁 window.open 的回應。
/// 建立 WebView 時 WebView2 會處理訊息迴圈，因此建立期間不持有分頁狀態的借用。
fn open_tab(
    tabs: &Shared,
    parent: Parent,
    builder: WebViewBuilder<'_>,
) -> wry::Result<NewWindowResponse> {
    let (id, bounds, login) = {
        let mut tabs = tabs.borrow_mut();
        tabs.next += 1;
        (tabs.next, tabs.bounds, tabs.login.clone())
    };
    let title = Rc::new(RefCell::new(String::new()));
    let weak = Rc::downgrade(tabs);
    let builder = match login {
        Some(script) => builder.with_initialization_script(script),
        None => builder,
    };
    let view = builder
        .with_visible(false)
        .with_bounds(bounds)
        .with_document_title_changed_handler({
            let (title, weak) = (title.clone(), weak.clone());
            move |text| {
                if let Ok(mut title) = title.try_borrow_mut() {
                    *title = text;
                }
                touch(&weak, |tabs| tabs.changed = true);
            }
        })
        .with_new_window_req_handler(move |_, features| {
            let Some(tabs) = weak.upgrade() else {
                return NewWindowResponse::Deny;
            };
            let builder = WebViewBuilder::new().with_environment(features.opener.environment);
            open_tab(&tabs, parent, builder).unwrap_or(NewWindowResponse::Deny)
        })
        .build_as_child(&parent)?;
    let response = NewWindowResponse::Create {
        webview: view.webview(),
    };
    let mut tabs = tabs.borrow_mut();
    tabs.list.push(Tab { id, view, title });
    tabs.active = tabs.list.len() - 1;
    tabs.changed = true;
    tabs.reveal = true;
    Ok(response)
}

/// 對目前分頁執行操作（上一頁、重新整理等）。
fn on_active(tabs: &Shared, f: impl FnOnce(&WebView) -> wry::Result<()>) {
    if let Ok(tabs) = tabs.try_borrow()
        && let Some(tab) = tabs.list.get(tabs.active)
        && let Err(e) = f(&tab.view)
    {
        eprintln!("內嵌瀏覽器操作失敗：{e}");
    }
}

/// 分頁列上的圖示。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glyph {
    Back,
    Forward,
    Reload,
    Home,
    Close,
    Previous,
    Next,
}

/// 圖示字型：Windows 內建的 Segoe 圖示字型有向量圖示；找不到字型時改用一般字型裡的符號。
#[derive(Clone, Copy)]
struct Glyphs(Option<&'static str>);

impl Glyphs {
    const FONTS: [&'static str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];

    fn detect(window: &Window) -> Self {
        let installed = window.text_system().all_font_names();
        Self(
            Self::FONTS
                .into_iter()
                .find(|font| installed.iter().any(|name| name.as_str() == *font)),
        )
    }

    fn symbol(self, glyph: Glyph) -> &'static str {
        let icons = self.0.is_some();
        match glyph {
            Glyph::Back if icons => "\u{e72b}",
            Glyph::Forward if icons => "\u{e72a}",
            Glyph::Reload if icons => "\u{e72c}",
            Glyph::Home if icons => "\u{e80f}",
            Glyph::Close if icons => "\u{e711}",
            Glyph::Previous if icons => "\u{e76b}",
            Glyph::Next if icons => "\u{e76c}",
            Glyph::Back => "←",
            Glyph::Forward => "→",
            Glyph::Reload => "↻",
            Glyph::Home => "⌂",
            Glyph::Close => "×",
            Glyph::Previous => "‹",
            Glyph::Next => "›",
        }
    }
}

/// 導覽按鈕的圖示、自動化代號、無障礙名稱與動作。代號沿用先前的文字按鈕，UI 自動化不受影響。
type NavAction = fn(&WebView, &str) -> wry::Result<()>;
const NAV: [(Glyph, &str, &str, NavAction); 4] = [
    (Glyph::Back, "back", "上一頁", |v, _| v.go_back()),
    (Glyph::Forward, "forward", "下一頁", |v, _| {
        v.go_forward()
    }),
    (Glyph::Reload, "reload", "重新整理", |v, _| v.reload()),
    (Glyph::Home, "home", "回到首頁", WebView::load_url),
];

/// 捲動箭頭每按一次移動的距離（邏輯像素）。
const ARROW_STEP: f32 = 160.;

/// 分頁列的水平偏移量（0 到 -max）加上 `delta` 之後夾回範圍內。
fn scrolled(offset: f32, max: f32, delta: f32) -> f32 {
    (offset + delta).clamp(-max.max(0.), 0.)
}

/// 只有圖示的按鈕：32 像素見方、有鍵盤焦點外框，名稱由無障礙標籤提供。
fn icon_button(
    p: &Palette,
    glyphs: Glyphs,
    glyph: Glyph,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (focus, hover) = (p.focus, p.hover);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .size_8()
        .rounded_md()
        .text_sm()
        .text_color(p.text)
        .when_some(glyphs.0, |d, font| d.font_family(font))
        .border_2()
        .border_color(gpui_kit::transparent_black())
        .hover(move |s| s.bg(hover))
        .focus_visible(move |s| s.border_color(focus))
        .on_click(on_click)
        .child(glyphs.symbol(glyph))
}

pub(crate) struct Browser {
    uid: Option<String>,
    home: &'static str,
    parent: Parent,
    tabs: Shared,
    /// 已套用到 WebView 的位置、目前分頁、分頁數與是否顯示；有變動才呼叫 Win32。
    applied: Option<(Rect, usize, usize, bool)>,
    /// 分頁列的水平捲動：分頁超出寬度時用滾輪或兩側箭頭移動。
    strip: ScrollHandle,
    /// 上次畫分頁列時是否顯示了捲動箭頭；與實際版面不同時要重畫。
    arrows: Cell<bool>,
    glyphs: Glyphs,
    context: WebContext,
}

impl Browser {
    /// 直接載入入口首頁，避免開啟其他網站時在背景登入儲值中心。
    pub fn new(
        window: &Window,
        data: PathBuf,
        uid: Option<&str>,
        home: &'static str,
        login_by_uid: bool,
        bounds: Rect,
    ) -> Result<Self> {
        let parent = parent_of(window)?;
        let tabs: Shared = Rc::default();
        {
            let mut tabs = tabs.borrow_mut();
            tabs.bounds = bounds;
            if login_by_uid {
                tabs.login = uid.map(auto_login);
            }
        }
        let mut context = WebContext::new(Some(data));
        let builder = WebViewBuilder::new_with_web_context(&mut context).with_url(home);
        open_tab(&tabs, parent, builder)?;
        Ok(Self {
            uid: uid.map(str::to_owned),
            home,
            parent,
            tabs,
            applied: None,
            strip: ScrollHandle::new(),
            arrows: Cell::new(false),
            glyphs: Glyphs::detect(window),
            context,
        })
    }

    /// 開新分頁載入網址並切換過去；與儲值頁共用同一份登入資料。
    pub fn open(&mut self, url: &str) -> Result<()> {
        let builder = WebViewBuilder::new_with_web_context(&mut self.context).with_url(url);
        open_tab(&self.tabs, self.parent, builder)?;
        Ok(())
    }

    /// 寫入官網活動的登入 cookie（與網站自己設定的屬性相同），之後開啟的活動頁會直接是登入狀態。
    /// 所有分頁共用同一份 WebView2 設定檔，所以寫在任一分頁即可。
    pub fn sign_in(&self, account_token: &str) -> Result<()> {
        // wry 以 cookie::Cookie::domain() 取網域，而它會去掉開頭的一個點；多放一個點，
        // 交給 WebView2 的才是 .swordofjustice.com（含 api 子網域），網站登出時也能一併清除。
        // ponytail: 依賴 wry 0.58 的這個轉換；升級 wry 後需確認 cookie 網域仍是 .swordofjustice.com。
        let cookie = wry::cookie::Cookie::build((ACCOUNT_COOKIE, account_token))
            .domain("..swordofjustice.com")
            .path("/")
            .secure(true)
            .http_only(true)
            .build();
        let tabs = self.tabs.borrow();
        let Some(tab) = tabs.list.first() else {
            bail!("內嵌瀏覽器沒有分頁");
        };
        tab.view.set_cookie(&cookie)?;
        Ok(())
    }

    /// 建立此瀏覽器時使用的角色 UID。
    pub fn uid(&self) -> Option<&str> {
        self.uid.as_deref()
    }

    /// 移除使用者關閉或已被網頁關閉的分頁；分頁列需要重繪時回傳 true。
    pub fn poll(&mut self) -> bool {
        let (removed, changed) = {
            let Ok(mut tabs) = self.tabs.try_borrow_mut() else {
                return false;
            };
            let mut closed = std::mem::take(&mut tabs.closed);
            // 網頁呼叫 window.close()（或開啟者關閉彈出視窗）時，WebView2 直接銷毀分頁的容器視窗；
            // 容器不存在時讀不到位置，藉此移除失效分頁。
            closed.extend(
                tabs.list
                    .iter()
                    .filter(|tab| tab.view.bounds().is_err())
                    .map(|tab| tab.id),
            );
            let mut removed = Vec::new();
            if !closed.is_empty() {
                let (gone, kept): (Vec<Tab>, Vec<Tab>) = std::mem::take(&mut tabs.list)
                    .into_iter()
                    .partition(|tab| closed.contains(&tab.id));
                tabs.list = kept;
                tabs.active = tabs.active.min(tabs.list.len().saturating_sub(1));
                removed = gone;
                tabs.reveal = true;
            }
            let changed = std::mem::take(&mut tabs.changed) || !removed.is_empty();
            (removed, changed)
        };
        // 釋放 WebView 會處理訊息迴圈，放在借用之外。
        drop(removed);
        // 捲動箭頭要跟實際版面一致：分頁超出寬度才出現，放得下就消失。
        changed || (self.strip.max_offset().x > px(0.)) != self.arrows.get()
    }

    /// 讓 WebView 貼齊內容區；離開該入口時全部隱藏。
    pub fn sync(&mut self, bounds: Rect, visible: bool) {
        let Ok(mut tabs) = self.tabs.try_borrow_mut() else {
            return;
        };
        tabs.bounds = bounds;
        let state = (bounds, tabs.active, tabs.list.len(), visible);
        if self.applied == Some(state) {
            return;
        }
        self.applied = Some(state);
        let width = bounds.size.to_logical::<f64>(1.).width;
        let zoom = (width / PAGE_WIDTH).clamp(0.6, 1.);
        for (index, tab) in tabs.list.iter().enumerate() {
            if let Err(e) = tab
                .view
                .set_bounds(bounds)
                .and_then(|()| tab.view.zoom(zoom))
                .and_then(|()| tab.view.set_visible(visible && index == tabs.active))
            {
                eprintln!("內嵌瀏覽器版面更新失敗：{e}");
            }
        }
    }

    /// 分頁列：上一頁、下一頁、重新整理、回到首頁（圖示按鈕）與分頁。只剩一個分頁時不能關閉。
    /// 分頁超出寬度時可用滾輪或兩側箭頭捲動；新增、選取或關閉分頁後，目前分頁會捲進可見範圍。
    pub fn bar(&self, p: &Palette) -> Div {
        let home = self.home;
        let nav = NAV.map(|(glyph, id, label, act)| {
            let tabs = self.tabs.clone();
            icon_button(p, self.glyphs, glyph, id, label, move |_, _, _| {
                on_active(&tabs, |v| act(v, home))
            })
            .accessibility_id(id)
        });
        let (active, reveal) = self
            .tabs
            .try_borrow_mut()
            .map(|mut tabs| (tabs.active, std::mem::take(&mut tabs.reveal)))
            .unwrap_or_default();
        if reveal {
            self.strip.scroll_to_item(active);
        }
        let items: Vec<_> = self
            .tabs
            .try_borrow()
            .map(|tabs| {
                let closable = tabs.list.len() > 1;
                tabs.list
                    .iter()
                    .enumerate()
                    .map(|(index, tab)| self.tab(p, tab, index == tabs.active, closable))
                    .collect()
            })
            .unwrap_or_default();
        let overflow = self.strip.max_offset().x > px(0.);
        self.arrows.set(overflow);
        let arrow = |glyph: Glyph, id: &'static str, label: &'static str, delta: f32| {
            let strip = self.strip.clone();
            icon_button(p, self.glyphs, glyph, id, label, move |_, window, _| {
                let offset = strip.offset();
                let x = scrolled(f32::from(offset.x), f32::from(strip.max_offset().x), delta);
                strip.set_offset(point(px(x), offset.y));
                window.refresh();
            })
            .accessibility_id(id)
        };
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .h(px(BAR))
            .px_2()
            .bg(p.sidebar)
            .border_b_1()
            .border_color(p.border)
            .children(nav)
            .child(
                div()
                    .w(px(1.))
                    .h(px(18.))
                    .mx_1()
                    .flex_shrink_0()
                    .bg(p.border),
            )
            .when(overflow, |d| {
                d.child(arrow(
                    Glyph::Previous,
                    "tabs-previous",
                    "向左捲動分頁",
                    ARROW_STEP,
                ))
            })
            .child(
                div()
                    .id("tab-strip")
                    .accessibility_id("tab-strip")
                    .role(Role::TabList)
                    .aria_label("分頁")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .overflow_x_scroll()
                    .track_scroll(&self.strip)
                    .children(items),
            )
            .when(overflow, |d| {
                d.child(arrow(Glyph::Next, "tabs-next", "向右捲動分頁", -ARROW_STEP))
            })
    }

    fn tab(&self, p: &Palette, tab: &Tab, active: bool, closable: bool) -> Stateful<Div> {
        let id = tab.id;
        let title = tab
            .title
            .try_borrow()
            .map(|t| t.trim().to_owned())
            .unwrap_or_default();
        let title = if title.is_empty() {
            "載入中…".to_owned()
        } else {
            title
        };
        let (hover, focus) = (p.hover, p.focus);
        let select = self.tabs.clone();
        let close = self.tabs.clone();
        div()
            .id(("tab", id as usize))
            .accessibility_id(format!("tab-{id}"))
            .role(Role::Tab)
            .aria_label(title.clone())
            .aria_selected(active)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_1()
            .min_w(px(96.))
            .max_w(px(200.))
            .h(px(32.))
            .pl_3()
            .pr_1()
            .rounded_md()
            .text_sm()
            .border_2()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(move |s| s.border_color(focus))
            .map(|d| {
                if active {
                    d.bg(p.surface).font_weight(FontWeight::MEDIUM)
                } else {
                    d.text_color(p.muted).hover(move |s| s.bg(hover))
                }
            })
            .on_click(move |_, window, _| {
                if let Ok(mut tabs) = select.try_borrow_mut()
                    && let Some(index) = tabs.list.iter().position(|tab| tab.id == id)
                {
                    tabs.active = index;
                    tabs.reveal = true;
                }
                window.refresh();
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title.clone()),
            )
            .when(closable, |d| {
                d.child(
                    icon_button(
                        p,
                        self.glyphs,
                        Glyph::Close,
                        ("close", id as usize),
                        format!("關閉分頁：{title}"),
                        move |_, window, cx| {
                            cx.stop_propagation();
                            if let Ok(mut tabs) = close.try_borrow_mut() {
                                tabs.closed.push(id);
                            }
                            window.refresh();
                        },
                    )
                    .size_6()
                    .accessibility_id(format!("tab-close-{id}"))
                    .text_color(p.muted),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_buttons_keep_their_ids_and_have_accessible_names() {
        let ids: Vec<_> = NAV.iter().map(|(_, id, _, _)| *id).collect();
        assert_eq!(
            ids,
            ["back", "forward", "reload", "home"],
            "代號沿用先前的文字按鈕，UI 自動化不受影響"
        );
        let mut labels: Vec<_> = NAV.iter().map(|(_, _, label, _)| *label).collect();
        assert!(labels.iter().all(|label| !label.trim().is_empty()));
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), NAV.len(), "每個圖示按鈕的名稱都不同");
    }

    #[test]
    fn every_glyph_has_its_own_symbol_in_both_font_modes() {
        let all = [
            Glyph::Back,
            Glyph::Forward,
            Glyph::Reload,
            Glyph::Home,
            Glyph::Close,
            Glyph::Previous,
            Glyph::Next,
        ];
        for glyphs in [Glyphs(Some("Segoe MDL2 Assets")), Glyphs(None)] {
            let mut symbols: Vec<_> = all.iter().map(|&glyph| glyphs.symbol(glyph)).collect();
            assert!(symbols.iter().all(|symbol| !symbol.is_empty()));
            symbols.sort_unstable();
            symbols.dedup();
            assert_eq!(symbols.len(), all.len(), "每個圖示的符號都不同");
        }
        // 沒有圖示字型時不能送出私用區字元，否則會顯示缺字方框。
        assert!(all.iter().all(|&glyph| {
            Glyphs(None)
                .symbol(glyph)
                .chars()
                .all(|c| !('\u{e000}'..='\u{f8ff}').contains(&c))
        }));
    }

    #[test]
    fn scroll_arrows_stay_inside_the_strip() {
        assert_eq!(scrolled(0., 300., -ARROW_STEP), -160.);
        assert_eq!(
            scrolled(-200., 300., -ARROW_STEP),
            -300.,
            "右端不超過可捲動範圍"
        );
        assert_eq!(scrolled(-100., 300., ARROW_STEP), 0., "左端停在開頭");
        assert_eq!(scrolled(0., 0., -ARROW_STEP), 0., "放得下時不捲動");
        assert_eq!(
            scrolled(-10., -5., ARROW_STEP),
            0.,
            "異常的範圍也不會往外捲"
        );
    }
}
