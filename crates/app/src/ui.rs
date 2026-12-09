//! 主視窗、鍵盤操作與原生系統匣選單。
use crate::runtime::{Action, Runtime};
use anyhow::Result;
use gpui_kit::{
    App, AppContext, Bounds, Context, Div, IntoElement, QuitMode, Render, Role, TitlebarOptions,
    Window, WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use std::{sync::Arc, time::Duration};
use tray_icon::{
    Icon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem},
};

const TITLE: &str = "逆水寒每日福利";
struct Dashboard(Arc<Runtime>);
fn panel(title: &'static str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded_md()
        .bg(rgb(0xffffff))
        .child(div().text_lg().text_color(rgb(0x17675f)).child(title))
}
impl Dashboard {
    fn button(&self, id: &'static str, label: String, action: Action) -> impl IntoElement {
        let runtime = self.0.clone();
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .accessibility_id(id)
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(0x195b58))
            .text_color(rgb(0xffffff))
            .hover(|s| s.bg(rgb(0x236e66)))
            .focus(|s| s.border_2().border_color(rgb(0xe4ab44)))
            .on_click(move |_, _, _| runtime.act(action))
            .child(label)
    }
}
impl Render for Dashboard {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let m = self.0.model();
        let settings = &m.settings;
        let row = || div().flex().flex_wrap().gap_2();
        div()
            .id("dashboard")
            .size_full()
            .overflow_y_scroll()
            .font_family("Microsoft JhengHei UI")
            .bg(rgb(0xeef4f3))
            .text_color(rgb(0x192f31))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p_4()
                    .gap_2()
                    .child(panel("帳號狀態").children(m.account.clone()))
                    .child(
                        panel("今日進度")
                            .child(format!("上次執行　{}", m.result()))
                            .child(format!("下次執行　{}（台北時間）", m.next_label()))
                            .child(
                                row()
                                    .child(self.button("run", "立即執行".into(), Action::Run))
                                    .child(self.button(
                                        "bind",
                                        "綁定／重新綁定".into(),
                                        Action::Bind,
                                    )),
                            ),
                    )
                    .when(!m.notice.is_empty(), |d| {
                        d.child(div().text_color(rgb(0x9c3714)).child(m.notice.clone()))
                    })
                    .child(
                        panel("設定")
                            .child(format!("每日執行時間　{}", settings.time.format("%H:%M")))
                            .child(
                                row()
                                    .child(self.button("hour", "小時 +1".into(), Action::Hour))
                                    .child(self.button("minute", "分鐘 +1".into(), Action::Minute))
                                    .child(self.button(
                                        "autostart",
                                        format!(
                                            "開機自動啟動：{}",
                                            if settings.autostart { "開" } else { "關" }
                                        ),
                                        Action::Autostart,
                                    ))
                                    .child(
                                        self.button(
                                            "pause",
                                            if settings.paused {
                                                "恢復排程"
                                            } else {
                                                "暫停排程"
                                            }
                                            .into(),
                                            Action::Pause,
                                        ),
                                    ),
                            ),
                    )
                    .child(panel("最近紀錄").children(m.lines.clone())),
            )
    }
}

fn open(runtime: &Arc<Runtime>, cx: &mut App) -> Result<()> {
    if let Some(window) = cx.windows().first() {
        window.update(cx, |_, window, _| window.activate_window())?;
        return Ok(());
    }
    gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(660.), px(740.)),
                cx,
            ))),
            window_min_size: Some(size(px(420.), px(360.))),
            titlebar: Some(TitlebarOptions {
                title: Some(TITLE.into()),
                ..Default::default()
            }),
            ..Default::default()
        },
        cx,
        |_, cx| cx.new(|_| Dashboard(runtime.clone())),
    )?;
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
            if revision != Some(m.revision) {
                revision = Some(m.revision);
                pause.set_text(if m.settings.paused {
                    "恢復排程"
                } else {
                    "暫停排程"
                });
                run.set_enabled(!m.busy);
                let tip = if m.notice.is_empty() {
                    m.result()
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
