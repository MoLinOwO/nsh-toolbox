//! 設定頁用的控制項：開關與加減器。
use crate::{
    runtime::{Action, Runtime},
    theme::Palette,
};
use gpui_kit::{Div, FontWeight, Role, SharedString, Stateful, Toggled, div, prelude::*, px, rgba};
use std::sync::Arc;

const TRACK_WIDTH: f32 = 40.;
const TRACK_HEIGHT: f32 = 24.;
/// 加減器中間「數字加單位」的固定寬度；位數或字寬改變時，兩側的按鈕不會移位。
const VALUE_WIDTH: f32 = 56.;

/// 一整列可點的開關：左側說明，右側滑塊。
/// 關閉時軌道只有描邊、旋鈕較小；開啟時軌道填滿強調色、旋鈕較大，不靠顏色也分得出來。
/// 鍵盤焦點（Tab）顯示 2 像素外框。
pub(super) fn switch(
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
    let (fill, edge, knob, knob_size) = if on {
        (p.accent, p.accent, p.on_accent, 16.)
    } else {
        (rgba(0), p.control, p.control, 12.)
    };
    let (focus, hover) = (p.focus, p.hover);
    div()
        .id(id.clone())
        .role(Role::Switch)
        .aria_label(label)
        .aria_description(hint)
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
        .border_2()
        .border_color(gpui_kit::transparent_black())
        .hover(move |s| s.bg(hover))
        .focus_visible(move |s| s.border_color(focus))
        .on_click(move |_, _, _| runtime.act(action))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().text_sm().child(label))
                .child(div().text_xs().text_color(p.muted).child(hint)),
        )
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .w(px(TRACK_WIDTH))
                .h(px(TRACK_HEIGHT))
                .px(px(2.))
                .rounded_full()
                .border_2()
                .border_color(edge)
                .bg(fill)
                .when(on, |d| d.justify_end())
                .child(div().size(px(knob_size)).rounded_full().bg(knob)),
        )
}

/// 加減器名稱的位置：標題放在前面，或單位緊接在數字後面（例如「00時」）。
#[derive(Clone, Copy)]
pub(super) enum Label {
    Before(&'static str),
    After(&'static str),
}

pub(super) fn stepper(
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
        let focus = p.focus;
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
            .border_2()
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.opacity(0.8))
            .focus_visible(move |s| s.border_color(focus))
            .on_click(move |_, _, _| runtime.act(action))
            .child(sign)
    };
    div()
        .flex()
        .items_center()
        .gap_2()
        .when(matches!(label, Label::Before(_)), |d| {
            d.child(
                div()
                    .min_w(px(28.))
                    .text_xs()
                    .text_color(p.muted)
                    .child(name),
            )
        })
        .child(small(format!("{key}-down").into(), "−", actions[0]))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_baseline()
                .justify_center()
                .w(px(VALUE_WIDTH))
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(value),
                )
                .when(matches!(label, Label::After(_)), |d| {
                    d.child(div().pl_0p5().text_sm().text_color(p.muted).child(name))
                }),
        )
        .child(small(format!("{key}-up").into(), "+", actions[1]))
}
