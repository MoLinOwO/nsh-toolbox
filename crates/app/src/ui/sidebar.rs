//! 左側欄：標題、導覽、流派人物圖與精簡狀態。
use super::{Dashboard, Page, SIDEBAR, TITLE, dot, pressable, tone};
use crate::{runtime::Model, theme::Palette, updater};
use gpui_kit::{Context, Div, FontWeight, ObjectFit, Role, div, img, prelude::*, px};

/// 人物圖在空間充足時的高度：側欄內寬（扣掉左右內距）乘上內建人物圖（360×480）的寬高比。
const ART_HEIGHT: f32 = (SIDEBAR - 24.) * 480. / 360.;

impl Dashboard {
    pub(super) fn sidebar(&self, m: &Model, p: &Palette, cx: &mut Context<Self>) -> Div {
        let (status, status_tone) = m.status();
        // 跟隨角色流派時，人物圖與圖示也跟著角色的流派換。
        let accent = m.effective_accent();
        let nav = Page::ALL.map(|page| {
            let selected = page == self.page;
            let (focus, hover) = (p.focus, p.hover);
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
                .py_1p5()
                .rounded_md()
                .text_sm()
                .border_2()
                .border_color(gpui_kit::transparent_black())
                .focus_visible(move |s| s.border_color(focus))
                .map(|d| {
                    if selected {
                        // 選取項目用卡片底色承載強調色文字，對比不受側欄底色影響。
                        d.bg(p.surface)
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
        // 人物圖只占導覽與狀態之間的空白：空間充足時貼著狀態列，不足時整張縮小，不會蓋到導覽。
        let art = accent.art().map(|art| {
            // 圖片本身當 flex 項目：高度由收縮後的實際大小決定，避免百分比高度吃到收縮前的 ART_HEIGHT。
            img(art)
                .w_full()
                .flex_basis(px(ART_HEIGHT))
                .flex_shrink(1.)
                .min_h_0()
                .object_fit(ObjectFit::Contain)
                .aria_label(format!("{}人物圖", accent.label()))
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
                            .child(img(accent.icon()).size(px(24.))),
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
            .child(super::account_topup(p, "nav-account-topup"))
            .when(m.show_kk_site(), |d| {
                d.child(pressable(
                    p,
                    "kk-site",
                    "幫會網站 ↗",
                    false,
                    true,
                    |_, _, cx| cx.open_url("https://kk-community.seesomething842.chatgpt.site/"),
                ))
            })
            .child(div().flex_1().min_h_0())
            .children(art)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .id("sidebar-status")
                            .accessibility_id("sidebar-status")
                            .role(Role::Status)
                            .aria_label(format!("目前狀態：{status}"))
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .text_sm()
                            .child(dot(tone(p, status_tone).0))
                            .child(div().flex_1().min_w_0().truncate().child(status)),
                    )
                    .child(
                        div()
                            .px_2()
                            .text_xs()
                            .text_color(p.muted)
                            .child(format!("v{}", updater::current_version())),
                    ),
            )
    }
}
