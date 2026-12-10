//! 介面主題：淺色、深色或跟隨系統，搭配台服流派配色與霧化玻璃。
//! 文字與控制項顏色依 WCAG 對比度驗算：流派色對比不足時，沿原色相往白或黑微調，
//! 內建流派與主題包新增的流派都適用。
use crate::theme_pack::Tones;
use gpui_kit::{Rgba, WindowAppearance, rgb, rgba};
use serde::{Deserialize, Serialize};

/// 明暗模式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "跟隨系統",
            Self::Light => "淺色",
            Self::Dark => "深色",
        }
    }
}

pub(crate) use crate::theme_pack::Accent;

/// 一次繪製使用的所有顏色。
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub dark: bool,
    pub bg: Rgba,
    pub sidebar: Rgba,
    pub surface: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    /// 次要文字；在所有底色與中性淡底上至少 4.5:1。
    pub muted: Rgba,
    /// 強調色：文字與填色都可用，在頁面底色、卡片與自己的淡底上至少 4.5:1，
    /// 在側欄上至少 3:1（側欄的選取項目改用卡片底色承載文字）。
    pub accent: Rgba,
    pub accent_soft: Rgba,
    /// 強調色填色上的文字，至少 4.5:1。
    pub on_accent: Rgba,
    pub hover: Rgba,
    pub good: Rgba,
    pub good_soft: Rgba,
    pub warn: Rgba,
    pub warn_soft: Rgba,
    /// 錯誤文字與標記，淡底為 `danger_soft`；至少 4.5:1。
    pub danger: Rgba,
    pub danger_soft: Rgba,
    pub neutral_soft: Rgba,
    /// 鍵盤焦點外框，與底色及強調色淡底至少 3:1。
    pub focus: Rgba,
    /// 關閉狀態的開關描邊與旋鈕等控制項邊界，與底色至少 3:1。
    pub control: Rgba,
}

/// 文字對比的目標值。WCAG AA 要求 4.5，多留一點餘裕吸收 8 位元取整與半透明疊色的誤差。
const TEXT_CONTRAST: f32 = 4.55;
/// 控制項邊界與焦點外框的目標值（WCAG 非文字對比要求 3）。
const CONTROL_CONTRAST: f32 = 3.05;

fn soft(hex: u32, alpha: u32) -> Rgba {
    rgba((hex << 8) | alpha)
}

fn fraction(alpha: u32) -> f32 {
    alpha as f32 / 255.0
}

/// WCAG 相對亮度，0（黑）到 1（白）。
fn luminance(hex: u32) -> f32 {
    let channel = |shift: u32| {
        let value = ((hex >> shift) & 0xff) as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

/// WCAG 對比度，1（相同）到 21（黑白）。
fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// 把 `hex` 以 `amount`（0～1）混進 `base`。
fn mix(base: u32, hex: u32, amount: f32) -> u32 {
    let channel = |value: u32, shift: u32| ((value >> shift) & 0xff) as f32;
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        let blended = channel(base, shift) * (1.0 - amount) + channel(hex, shift) * amount;
        out | ((blended.round() as u32) << shift)
    })
}

/// `fg` 在每個 `grounds` 上，以及（有 `tint` 時）疊上半透明 `tint`（顏色、透明度）之後，
/// 對比都達到 `min`。
fn readable(fg: u32, grounds: &[u32], tint: Option<(u32, f32)>, min: f32) -> bool {
    grounds.iter().all(|&ground| {
        contrast(fg, ground) >= min
            && tint.is_none_or(|(hex, amount)| contrast(fg, mix(ground, hex, amount)) >= min)
    })
}

/// 從 `hex` 往白（`lighten`）或黑一步步混色，回傳第一個通過 `ok` 的顏色。
/// 原色已通過就原樣回傳，所以只有對比不足的流派色會被調整。
fn legible(hex: u32, lighten: bool, ok: impl Fn(u32) -> bool) -> u32 {
    let end = if lighten { 0xffffff } else { 0x000000 };
    (0..=64)
        .map(|step| mix(hex, end, step as f32 / 64.0))
        .find(|&candidate| ok(candidate))
        .unwrap_or(end)
}

impl Palette {
    pub fn new(mode: ThemeMode, accent: Accent, appearance: WindowAppearance, glass: bool) -> Self {
        let dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        Self::build(dark, accent.tones(), glass)
    }

    fn build(dark: bool, tones: Tones, glass: bool) -> Self {
        let tint = 0.06;
        // 對比一律以不透明的底色計算；霧化玻璃只降低背景透明度，讓系統的模糊效果透出來。
        let (bg, sidebar, surface) = if dark {
            (
                mix(0x14181a, tones.dark, tint * 0.25),
                mix(0x1a1f22, tones.dark, tint * 0.3),
                mix(0x20262a, tones.dark, tint * 0.2),
            )
        } else {
            (
                mix(0xf3f5f4, tones.secondary, tint),
                mix(0xe8edeb, tones.light, tint * 0.5 + 0.04),
                mix(0xffffff, tones.secondary, tint * 0.3),
            )
        };
        let grounds = [bg, sidebar, surface];
        // 強調色與狀態色的文字只出現在頁面與卡片上；側欄只放它們的圖形（圓點、選取條）。
        let pages = [bg, surface];
        // 疊在底色上的中性色：深色用白、淺色用黑；以及各種淡底的透明度。
        let (ink, accent_alpha, status_alpha, neutral_alpha) = if dark {
            (0xffffff, 0x2e, 0x26, 0x10)
        } else {
            (0x000000, 0x1f, 0x1f, 0x0c)
        };
        let alpha = |opaque: u32, frosted: u32| if glass { frosted } else { opaque };
        // 往白（深色）或黑（淺色）微調，直到文字在底色與自己的淡底上都夠清楚。
        let tuned = |hex: u32, tint_alpha: u32| {
            legible(hex, dark, |c| {
                readable(c, &pages, Some((c, fraction(tint_alpha))), TEXT_CONTRAST)
                    && readable(c, &grounds, None, CONTROL_CONTRAST)
            })
        };
        let accent = tuned(if dark { tones.dark } else { tones.light }, accent_alpha);
        let (good, warn, danger) = if dark {
            (
                tuned(0x62c48e, status_alpha),
                tuned(0xe5a94f, status_alpha),
                tuned(0xff8a80, status_alpha),
            )
        } else {
            (
                tuned(0x2c8550, status_alpha),
                tuned(0xb06d10, status_alpha),
                tuned(0xc62828, status_alpha),
            )
        };
        let text = if dark { 0xe7ecee } else { 0x1b2826 };
        let muted = legible(if dark { 0x98a5ab } else { 0x5d6c69 }, dark, |c| {
            readable(
                c,
                &grounds,
                Some((ink, fraction(neutral_alpha))),
                TEXT_CONTRAST,
            )
        });
        let control = legible(mix(surface, text, 0.5), dark, |c| {
            readable(c, &grounds, None, CONTROL_CONTRAST)
        });
        let on_accent = if contrast(accent, 0xffffff) >= contrast(accent, 0x111518) {
            0xffffff
        } else {
            0x111518
        };
        Self {
            dark,
            bg: soft(bg, alpha(0xff, if dark { 0xb8 } else { 0xb0 })),
            sidebar: soft(sidebar, alpha(0xff, if dark { 0x8c } else { 0x80 })),
            surface: soft(surface, alpha(0xff, if dark { 0xcc } else { 0xd9 })),
            border: soft(ink, if dark { 0x1c } else { 0x14 }),
            text: rgb(text),
            muted: rgb(muted),
            accent: rgb(accent),
            accent_soft: soft(accent, accent_alpha),
            on_accent: rgb(on_accent),
            hover: soft(ink, if dark { 0x0d } else { 0x0a }),
            good: rgb(good),
            good_soft: soft(good, status_alpha),
            warn: rgb(warn),
            warn_soft: soft(warn, status_alpha),
            danger: rgb(danger),
            danger_soft: soft(danger, status_alpha),
            neutral_soft: soft(ink, neutral_alpha),
            focus: rgb(accent),
            control: rgb(control),
        }
    }

    /// 強調色色票本身（設定頁的色塊用）。
    pub fn swatch(&self, accent: Accent) -> Rgba {
        let tones = accent.tones();
        rgb(if self.dark { tones.dark } else { tones.light })
    }

    /// 色塊下半部的副色。
    pub fn swatch_secondary(accent: Accent) -> Rgba {
        rgb(accent.tones().secondary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn school(id: &str) -> Accent {
        Accent::try_from(id.to_owned()).expect("內建流派")
    }

    #[test]
    fn system_mode_follows_window_appearance() {
        let light = Palette::new(
            ThemeMode::System,
            school("suimeng"),
            WindowAppearance::Light,
            false,
        );
        let dark = Palette::new(
            ThemeMode::System,
            school("suimeng"),
            WindowAppearance::VibrantDark,
            false,
        );
        assert!(!light.dark && dark.dark);
        let forced = Palette::new(
            ThemeMode::Light,
            school("suimeng"),
            WindowAppearance::Dark,
            false,
        );
        assert!(!forced.dark, "淺色模式不受系統深色影響");
    }

    #[test]
    fn school_settings_round_trip() {
        for accent in Accent::all() {
            let text = serde_json::to_string(&accent).expect("序列化");
            assert_eq!(text, format!("\"{}\"", accent.key()));
            assert_eq!(serde_json::from_str::<Accent>(&text).ok(), Some(accent));
        }
        assert_eq!(
            serde_json::to_string(&ThemeMode::System).ok().as_deref(),
            Some("\"system\"")
        );
    }

    #[test]
    fn school_icons_and_glass() {
        for (index, accent) in Accent::all().enumerate() {
            assert_eq!(accent.0, index);
            let _ = accent.icon();
        }
        let suwen = school("suwen");
        let opaque = Palette::new(ThemeMode::Light, suwen, WindowAppearance::Light, false);
        let frosted = Palette::new(ThemeMode::Light, suwen, WindowAppearance::Light, true);
        assert_eq!(opaque.bg.a, 1.0);
        assert!(frosted.bg.a < 1.0 && frosted.surface.a < 1.0);
        let pink = opaque.accent;
        assert!(pink.r > pink.g && pink.r > pink.b, "素問淺色模式維持粉色");
        assert_eq!(
            opaque.swatch(suwen),
            rgb(0xd45d79),
            "設定頁色塊維持流派原色，不受對比微調影響"
        );
    }

    /// 獨立於實作的 WCAG 計算，供下面的對比檢查使用。
    fn luma(c: Rgba) -> f32 {
        let linear = |v: f32| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    fn ratio(a: Rgba, b: Rgba) -> f32 {
        let (a, b) = (luma(a), luma(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// 半透明的 `top` 疊在不透明的 `back` 上。
    fn over(top: Rgba, back: Rgba) -> Rgba {
        let blend = |t: f32, b: f32| b * (1.0 - top.a) + t * top.a;
        Rgba {
            r: blend(top.r, back.r),
            g: blend(top.g, back.g),
            b: blend(top.b, back.b),
            a: 1.0,
        }
    }

    fn assert_readable(p: &Palette, name: &str) {
        let mode = if p.dark { "深色" } else { "淺色" };
        for (ground, back) in [p.bg, p.sidebar, p.surface].into_iter().enumerate() {
            assert_eq!(back.a, 1.0, "對比以不透明底色計算");
            // 側欄（底色 1）只放強調色與狀態色的圖形，文字改用卡片底色承載。
            let text_min = |min: f32| if ground == 1 { 3.0 } else { min };
            let on = |what: &str, fg: Rgba, tint: Option<Rgba>, min: f32| {
                let plain = ratio(fg, back);
                assert!(
                    plain >= min,
                    "{name}{mode}：{what}在底色 {ground} 只有 {plain:.2}:1"
                );
                if let Some(tint) = tint {
                    let tinted = ratio(fg, over(tint, back));
                    assert!(
                        tinted >= min,
                        "{name}{mode}：{what}在淡底 {ground} 只有 {tinted:.2}:1"
                    );
                }
            };
            on("文字", p.text, None, 7.0);
            on("次要文字", p.muted, Some(p.neutral_soft), 4.5);
            on("強調色", p.accent, Some(p.accent_soft), text_min(4.5));
            on("成功色", p.good, Some(p.good_soft), text_min(4.5));
            on("警示色", p.warn, Some(p.warn_soft), text_min(4.5));
            on("錯誤色", p.danger, Some(p.danger_soft), text_min(4.5));
            on("控制項描邊", p.control, None, 3.0);
            on("焦點外框", p.focus, Some(p.accent_soft), 3.0);
        }
        let filled = ratio(p.on_accent, p.accent);
        assert!(
            filled >= 4.5,
            "{name}{mode}：強調色上的文字只有 {filled:.2}:1"
        );
    }

    #[test]
    fn every_school_is_readable_in_light_and_dark() {
        for accent in Accent::all() {
            for dark in [false, true] {
                assert_readable(&Palette::build(dark, accent.tones(), false), accent.key());
            }
        }
    }

    #[test]
    fn corrected_school_colors_keep_their_hue() {
        let hue = |c: Rgba| {
            let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
            let span = max - min;
            if span == 0.0 {
                return 0.0;
            }
            let sector = if max == c.r {
                ((c.g - c.b) / span).rem_euclid(6.0)
            } else if max == c.g {
                (c.b - c.r) / span + 2.0
            } else {
                (c.r - c.g) / span + 4.0
            };
            sector * 60.0
        };
        for accent in Accent::all() {
            for dark in [false, true] {
                let tones = accent.tones();
                let brand = rgb(if dark { tones.dark } else { tones.light });
                let drift = (hue(brand) - hue(Palette::build(dark, tones, false).accent)).abs();
                let drift = drift.min(360.0 - drift);
                assert!(drift <= 6.0, "{}的強調色色相偏移 {drift:.1}°", accent.key());
            }
        }
    }

    #[test]
    fn theme_pack_colors_stay_readable() {
        // 主題包可以帶入任意顏色；用粗網格掃過整個色彩立方體。
        let steps = [0x00, 0x40, 0x80, 0xc0, 0xff];
        for r in steps {
            for g in steps {
                for b in steps {
                    let brand = (r << 16) | (g << 8) | b;
                    let tones = Tones {
                        dark: brand,
                        light: brand,
                        secondary: (b << 16) | (r << 8) | g,
                    };
                    for dark in [false, true] {
                        assert_readable(
                            &Palette::build(dark, tones, false),
                            &format!("#{brand:06x}"),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn glass_changes_only_transparency() {
        for accent in Accent::all() {
            for dark in [false, true] {
                let solid = Palette::build(dark, accent.tones(), false);
                let frosted = Palette::build(dark, accent.tones(), true);
                for (a, b) in [
                    (solid.bg, frosted.bg),
                    (solid.sidebar, frosted.sidebar),
                    (solid.surface, frosted.surface),
                ] {
                    assert_eq!((a.r, a.g, a.b), (b.r, b.g, b.b));
                    assert!(b.a < 1.0);
                }
            }
        }
    }
}
