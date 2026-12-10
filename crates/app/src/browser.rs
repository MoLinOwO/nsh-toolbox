//! 主視窗「儲值中心」頁的內嵌瀏覽器（Windows WebView2）。
//! WebView 是主視窗的子視窗，疊在頁面內容區；分頁列由 GPUI 繪製。
//! 網頁要求開新視窗時改開成新分頁，並沿用原頁的 WebView2 環境，
//! 所以登入 SDK 這類依賴 window.opener 的流程照常運作。
//! 儲值頁載入後若尚未登入，自動以已綁定角色的 UID 登入。
use crate::{codes, theme::Palette, ui::pressable};
use anyhow::{Result, bail};
use gpui_kit::{Div, FontWeight, Role, Stateful, Window, div, prelude::*, px};
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::{
    cell::RefCell,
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
    let uid = serde_json::Value::from(uid).to_string();
    format!(
        r#"(() => {{
  const uid = {uid};
  if (location.hostname !== 'pay.envoygames.tw' || !location.pathname.includes('/nsh')) return;
  const key = 'nsh-toolbox-auto-login';
  if (sessionStorage.getItem(key)) return;
  const loggedIn = () => [...document.querySelectorAll('button, a')]
    .some(e => e.innerText.replace(/\s/g, '') === '登出');
  let tries = 0;
  const timer = setInterval(() => {{
    if (++tries > 80 || loggedIn()) return clearInterval(timer);
    const tab = document.querySelector('.roleid-tab-item');
    if (tab && !tab.classList.contains('active')) return tab.click();
    const input = document.querySelector('input[placeholder="請輸入角色ID"]');
    const button = document.querySelector('button.userid-login-btn');
    if (!input || !button) return;
    clearInterval(timer);
    sessionStorage.setItem(key, '1');
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(input, uid);
    input.dispatchEvent(new Event('input', {{ bubbles: true }}));
    const consent = [...document.querySelectorAll('input.bui-checkbox-input')]
      .find(c => (c.closest('label, div') || {{}}).innerText?.includes('同意'));
    if (consent && !consent.checked) consent.click();
    setTimeout(() => button.click(), 200);
  }}, 250);
}})();"#
    )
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

pub(crate) struct Browser {
    tabs: Shared,
    /// 已套用到 WebView 的位置、目前分頁、分頁數與是否顯示；有變動才呼叫 Win32。
    applied: Option<(Rect, usize, usize, bool)>,
    _context: WebContext,
}

impl Browser {
    /// 在主視窗建立瀏覽器並載入儲值頁；`uid` 為已綁定角色，用來自動登入。
    pub fn new(window: &Window, data: PathBuf, uid: Option<&str>, bounds: Rect) -> Result<Self> {
        let parent = parent_of(window)?;
        let tabs: Shared = Rc::default();
        {
            let mut tabs = tabs.borrow_mut();
            tabs.bounds = bounds;
            tabs.login = uid.map(auto_login);
        }
        let mut context = WebContext::new(Some(data));
        let builder = WebViewBuilder::new_with_web_context(&mut context).with_url(codes::TOPUP);
        open_tab(&tabs, parent, builder)?;
        Ok(Self {
            tabs,
            applied: None,
            _context: context,
        })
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
            }
            let changed = std::mem::take(&mut tabs.changed) || !removed.is_empty();
            (removed, changed)
        };
        // 釋放 WebView 會處理訊息迴圈，放在借用之外。
        drop(removed);
        changed
    }

    /// 讓 WebView 貼齊內容區；離開儲值中心頁時全部隱藏。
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

    /// 分頁列：上一頁、下一頁、重新整理、儲值首頁與分頁。只剩一個分頁時不能關閉。
    pub fn bar(&self, p: &Palette) -> Div {
        let nav = |id: &'static str, label: &'static str, act: fn(&WebView) -> wry::Result<()>| {
            let tabs = self.tabs.clone();
            pressable(p, id, label, false, true, move |_, _, _| {
                on_active(&tabs, act)
            })
        };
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
            .child(nav("back", "上一頁", WebView::go_back))
            .child(nav("forward", "下一頁", WebView::go_forward))
            .child(nav("reload", "重新整理", WebView::reload))
            .child(nav("home", "儲值首頁", |view| {
                view.load_url(codes::TOPUP)
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .pl_2()
                    .overflow_hidden()
                    .children(items),
            )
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
        let (hover, surface, muted) = (p.hover, p.surface, p.muted);
        let select = self.tabs.clone();
        let close = self.tabs.clone();
        div()
            .id(("tab", id as usize))
            .role(Role::Tab)
            .aria_label(title.clone())
            .aria_selected(active)
            .flex()
            .flex_shrink(1.)
            .items_center()
            .gap_1()
            .min_w(px(72.))
            .max_w(px(220.))
            .h(px(32.))
            .pl_3()
            .pr_1()
            .rounded_md()
            .text_sm()
            .cursor_pointer()
            .map(|d| {
                if active {
                    d.bg(surface).font_weight(FontWeight::MEDIUM)
                } else {
                    d.text_color(muted).hover(move |s| s.bg(hover))
                }
            })
            .on_click(move |_, window, _| {
                if let Ok(mut tabs) = select.try_borrow_mut()
                    && let Some(index) = tabs.list.iter().position(|tab| tab.id == id)
                {
                    tabs.active = index;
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
                    .child(title),
            )
            .when(closable, |d| {
                d.child(
                    div()
                        .id(("close", id as usize))
                        .role(Role::Button)
                        .aria_label("關閉分頁")
                        .px_1p5()
                        .rounded_sm()
                        .hover(move |s| s.bg(hover))
                        .child("×")
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            if let Ok(mut tabs) = close.try_borrow_mut() {
                                tabs.closed.push(id);
                            }
                            window.refresh();
                        }),
                )
            })
    }
}
