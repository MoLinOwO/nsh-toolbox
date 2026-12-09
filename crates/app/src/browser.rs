//! 儲值中心的內嵌瀏覽器（Windows WebView2）：上方是分頁列，網頁要求開新視窗時改開成新分頁。
//! 新分頁沿用原頁的 WebView2 環境，並交給網頁當作 window.open 的結果，
//! 所以登入 SDK 這類依賴 window.opener 的流程照常運作。
use crate::{
    codes,
    runtime::Runtime,
    theme::Palette,
    ui::{FONT, pressable},
};
use anyhow::{Result, bail};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, FontWeight, Global, IntoElement, Render,
    Role, Task, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    div, prelude::*, px, size,
};
use raw_window_handle::{
    HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle,
};
use std::{
    cell::RefCell,
    num::NonZeroIsize,
    rc::{Rc, Weak},
    sync::Arc,
    time::Duration,
};
use wry::{
    NewWindowResponse, Rect, WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows,
    WebViewExtWindows,
    dpi::{LogicalPosition, LogicalSize},
};

/// 分頁列高度（邏輯像素）；網頁畫面放在分頁列下方。
const BAR: f64 = 44.;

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
}

type Shared = Rc<RefCell<Tabs>>;

/// 瀏覽器視窗的 HWND；網頁要求開新視窗時，用它在同一個視窗內建立分頁。
#[derive(Clone, Copy)]
struct Parent(NonZeroIsize);

impl HasWindowHandle for Parent {
    #[allow(unsafe_code)]
    fn window_handle(&self) -> std::result::Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
        // SAFETY: Parent 只存在於 BrowserView 與其分頁的事件處理器；分頁（WebView）隨 BrowserView
        // 在瀏覽器視窗關閉時一起釋放，所以建立分頁時這個 HWND 一定仍然有效。
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

fn parent_of(window: &Window) -> Result<Parent> {
    match HasWindowHandle::window_handle(window)?.as_raw() {
        RawWindowHandle::Win32(handle) => Ok(Parent(handle.hwnd)),
        _ => bail!("內嵌瀏覽器只支援 Windows 視窗"),
    }
}

/// 網頁畫面的位置：分頁列以下的整個視窗。
fn content(window: &Window) -> Rect {
    let size = window.viewport_size();
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    Rect {
        position: LogicalPosition::new(0., BAR).into(),
        size: LogicalSize::new(width, (height - BAR).max(0.)).into(),
    }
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
    let (id, bounds) = {
        let mut tabs = tabs.borrow_mut();
        tabs.next += 1;
        (tabs.next, tabs.bounds)
    };
    let title = Rc::new(RefCell::new(String::new()));
    let weak = Rc::downgrade(tabs);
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

pub(crate) struct BrowserView {
    runtime: Arc<Runtime>,
    tabs: Shared,
    error: Option<String>,
    /// 已套用到 WebView 的位置、目前分頁與分頁數；有變動才呼叫 Win32。
    applied: Option<(Rect, usize, usize)>,
    _context: WebContext,
    _poll: Task<()>,
}

impl BrowserView {
    fn new(runtime: Arc<Runtime>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tabs: Shared = Rc::default();
        tabs.borrow_mut().bounds = content(window);
        // 儲值中心的登入保存在這裡，下次開啟不必重新登入。
        let mut context = WebContext::new(Some(runtime.paths.profile.with_file_name("webview")));
        let error = match parent_of(window) {
            Ok(parent) => {
                let builder =
                    WebViewBuilder::new_with_web_context(&mut context).with_url(codes::TOPUP);
                open_tab(&tabs, parent, builder).err().map(|e| {
                    format!(
                        "無法啟動內嵌瀏覽器，請確認已安裝 Microsoft Edge WebView2 執行階段：{e}"
                    )
                })
            }
            Err(e) => Some(format!("{e:#}")),
        };
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                if this
                    .update_in(cx, |view, window, cx| view.poll(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            runtime,
            tabs,
            error,
            applied: None,
            _context: context,
            _poll: poll,
        }
    }

    /// 移除使用者關閉或已被網頁關閉的分頁；分頁全部關閉時關閉視窗。
    fn poll(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (removed, changed, empty) = {
            let Ok(mut tabs) = self.tabs.try_borrow_mut() else {
                return;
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
            (removed, changed, tabs.list.is_empty())
        };
        // 釋放 WebView 會處理訊息迴圈，放在借用之外。
        drop(removed);
        if empty && self.error.is_none() {
            window.remove_window();
        } else if changed {
            cx.notify();
        }
    }

    fn select(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Ok(mut tabs) = self.tabs.try_borrow_mut()
            && let Some(index) = tabs.list.iter().position(|tab| tab.id == id)
        {
            tabs.active = index;
            cx.notify();
        }
    }

    fn close(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Ok(mut tabs) = self.tabs.try_borrow_mut() {
            tabs.closed.push(id);
        }
        self.poll(window, cx);
    }

    fn active(&self, f: impl FnOnce(&WebView) -> wry::Result<()>) {
        if let Ok(tabs) = self.tabs.try_borrow()
            && let Some(tab) = tabs.list.get(tabs.active)
            && let Err(e) = f(&tab.view)
        {
            eprintln!("內嵌瀏覽器操作失敗：{e}");
        }
    }

    /// 讓 WebView 貼齊分頁列下方，只顯示目前分頁。
    fn sync(&mut self, window: &Window) {
        let bounds = content(window);
        let Ok(mut tabs) = self.tabs.try_borrow_mut() else {
            return;
        };
        tabs.bounds = bounds;
        let state = (bounds, tabs.active, tabs.list.len());
        if self.applied == Some(state) {
            return;
        }
        self.applied = Some(state);
        for (index, tab) in tabs.list.iter().enumerate() {
            if let Err(e) = tab
                .view
                .set_bounds(bounds)
                .and_then(|()| tab.view.set_visible(index == tabs.active))
            {
                eprintln!("內嵌瀏覽器版面更新失敗：{e}");
            }
        }
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = {
            let m = self.runtime.model();
            Palette::new(
                m.settings.theme,
                m.settings.accent,
                window.appearance(),
                false,
            )
        };
        self.sync(window);
        // GPUI 的畫面疊在 WebView 子視窗之上；網頁區不上底色，WebView 才看得到。
        let root = div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(FONT)
            .text_color(p.text);
        if let Some(error) = &self.error {
            return root
                .bg(p.bg)
                .p_6()
                .gap_4()
                .child(div().text_sm().child(error.clone()))
                .child(div().flex().child(pressable(
                    &p,
                    "topup-system",
                    "改用系統瀏覽器開啟",
                    true,
                    true,
                    |_, _, cx| cx.open_url(codes::TOPUP),
                )));
        }
        let entity = cx.entity();
        let nav = |id: &'static str, label: &'static str, act: fn(&WebView) -> wry::Result<()>| {
            let entity = entity.clone();
            pressable(&p, id, label, false, true, move |_, _, cx| {
                entity.read(cx).active(act);
            })
        };
        let tabs = self.tabs.try_borrow().ok();
        let items: Vec<_> = tabs
            .iter()
            .flat_map(|tabs| {
                tabs.list
                    .iter()
                    .enumerate()
                    .map(move |(i, tab)| (i == tabs.active, tab))
            })
            .map(|(active, tab)| {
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
                    .on_click(cx.listener(move |view, _, _, cx| view.select(id, cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title),
                    )
                    .child(
                        div()
                            .id(("close", id as usize))
                            .role(Role::Button)
                            .aria_label("關閉分頁")
                            .px_1p5()
                            .rounded_sm()
                            .hover(move |s| s.bg(hover))
                            .child("×")
                            .on_click(cx.listener(move |view, _, window, cx| {
                                cx.stop_propagation();
                                view.close(id, window, cx);
                            })),
                    )
            })
            .collect();
        drop(tabs);
        root.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .h(px(BAR as f32))
                .flex_shrink_0()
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
                ),
        )
    }
}

struct BrowserWindow(AnyWindowHandle);
impl Global for BrowserWindow {}

/// 開啟儲值中心視窗；已開啟時移到最前面。
pub(crate) fn open(runtime: &Arc<Runtime>, cx: &mut App) -> Result<()> {
    if let Some(&BrowserWindow(handle)) = cx.try_global::<BrowserWindow>()
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return Ok(());
    }
    let runtime = runtime.clone();
    let (handle, _) = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1100.), px(780.)),
                cx,
            ))),
            window_min_size: Some(size(px(640.), px(480.))),
            window_background: WindowBackgroundAppearance::Transparent,
            titlebar: Some(TitlebarOptions {
                title: Some("儲值中心　逆水寒丨工具箱".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        cx,
        move |window, cx| cx.new(|cx| BrowserView::new(runtime, window, cx)),
    )?;
    cx.set_global(BrowserWindow(handle));
    Ok(())
}
