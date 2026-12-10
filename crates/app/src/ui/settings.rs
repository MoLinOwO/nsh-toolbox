//! 設定頁：以頁籤分成排程、外觀與更新，窄視窗也不必捲過整頁選項。
use super::{
    Dashboard, Page, button, card,
    controls::{Label, stepper, switch},
    update_text,
};
use crate::{
    runtime::{Action, Model, Runtime, UpdateState},
    schedule::Job,
    theme::{Accent, Palette, ThemeMode},
    updater,
};
use gpui_kit::{
    Context, Div, FontWeight, Role, SharedString, Window, div, img, linear_color_stop,
    linear_gradient, point, prelude::*, px,
};
use std::sync::Arc;

/// 設定頁的分類；目前的頁籤存在這一頁的元素狀態裡，離開設定頁再回來時從「排程」開始。
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Schedule,
    Appearance,
    Update,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Schedule, Self::Appearance, Self::Update];

    fn label(self) -> &'static str {
        match self {
            Self::Schedule => "排程",
            Self::Appearance => "外觀",
            Self::Update => "更新",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Self::Schedule => "settings-tab-schedule",
            Self::Appearance => "settings-tab-appearance",
            Self::Update => "settings-tab-update",
        }
    }
}

fn schedule(r: &Arc<Runtime>, m: &Model, p: &Palette) -> Div {
    let s = &m.settings;
    card(p, "排程")
        .child(switch(
            r,
            p,
            "schedule",
            "啟用每日排程",
            "總開關；關閉後只在按「執行」時處理",
            !s.paused,
            Action::Pause,
        ))
        // 設定頁固定依任務順序排列：依時間排序會讓剛調整的那一列移位，連點時按到別的任務。
        .children(m.settings_tasks().into_iter().map(|task| {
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
                        .gap_x_6()
                        .gap_y_2()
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
        )
}

fn appearance(r: &Arc<Runtime>, m: &Model, p: &Palette) -> Div {
    let s = &m.settings;
    // 色塊的選取狀態看實際套用的流派：跟隨角色流派時是角色的流派，否則是手動選的。
    let applied = m.effective_accent();
    let modes = ThemeMode::ALL.map(|mode| {
        let selected = s.theme == mode;
        let runtime = r.clone();
        let id: &'static str = match mode {
            ThemeMode::System => "theme-system",
            ThemeMode::Light => "theme-light",
            ThemeMode::Dark => "theme-dark",
        };
        let (focus, hover) = (p.focus, p.hover);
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
            .border_2()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(move |st| st.border_color(focus))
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
        let selected = applied == accent;
        let runtime = r.clone();
        let id = SharedString::from(format!("accent-{}", accent.key()));
        let focus = p.focus;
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
            .border_2()
            .border_color(gpui_kit::transparent_black())
            .focus_visible(move |st| st.border_color(focus))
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
    card(p, "外觀")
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
        .child(switch(
            r,
            p,
            "follow-school",
            "跟隨角色流派",
            "依綁定角色的流派自動套用主題色；手動選擇下方的流派會停止跟隨",
            s.follow_school,
            Action::FollowSchool,
        ))
        .when(s.follow_school, |d| {
            d.child(
                div()
                    .px_2()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("目前套用：{}", applied.label())),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .children(Accent::all().map(swatch)),
        )
        .child(div().flex().child(button(
            r,
            p,
            "update-themes",
            "更新流派主題",
            Action::UpdateThemes,
            false,
            !m.busy,
        )))
}

fn updates(r: &Arc<Runtime>, m: &Model, p: &Palette) -> Div {
    let working = matches!(m.update, UpdateState::Checking | UpdateState::Installing(_));
    card(p, "更新")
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
            m.settings.auto_update,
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
        )
}

impl Dashboard {
    pub(super) fn settings(
        &self,
        m: &Model,
        p: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let r = &self.runtime;
        let state = window.use_keyed_state("settings-tab", cx, |_, _| Tab::default());
        let current = *state.read(cx);
        let bar = div()
            .id("settings-tabs")
            .accessibility_id("settings-tabs")
            .role(Role::TabList)
            .aria_label("設定分類")
            .flex()
            .gap_1()
            .p_1()
            .rounded_lg()
            .bg(p.neutral_soft)
            .children(Tab::ALL.map(|tab| {
                let selected = tab == current;
                let state = state.clone();
                let (focus, hover) = (p.focus, p.hover);
                div()
                    .id(tab.id())
                    .role(Role::Tab)
                    .aria_label(tab.label())
                    .aria_selected(selected)
                    .accessibility_id(tab.id())
                    .focusable()
                    .tab_stop(true)
                    .cursor_pointer()
                    .flex_1()
                    .flex()
                    .justify_center()
                    .py_1()
                    .rounded_md()
                    .text_sm()
                    .border_2()
                    .border_color(gpui_kit::transparent_black())
                    .focus_visible(move |s| s.border_color(focus))
                    .map(|d| {
                        if selected {
                            d.bg(p.surface)
                                .text_color(p.accent)
                                .font_weight(FontWeight::SEMIBOLD)
                        } else {
                            d.text_color(p.muted).hover(move |s| s.bg(hover))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        state.update(cx, |current, cx| {
                            *current = tab;
                            cx.notify();
                        });
                        // 換頁籤時從頭看起，不沿用上一個頁籤的捲動位置。
                        this.scroll[Page::Settings as usize].set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    }))
                    .child(tab.label())
            }));
        let panel = match current {
            Tab::Schedule => schedule(r, m, p),
            Tab::Appearance => appearance(r, m, p),
            Tab::Update => updates(r, m, p),
        };
        div().flex().flex_col().gap_4().child(bar).child(
            div()
                .id("settings-panel")
                .accessibility_id("settings-panel")
                .role(Role::TabPanel)
                .aria_label(current.label())
                .child(panel),
        )
    }
}
