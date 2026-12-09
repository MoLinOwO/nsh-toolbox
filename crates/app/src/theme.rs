//! 介面主題：淺色、深色或跟隨系統，搭配台服流派配色與霧化玻璃。
use gpui_kit::{Image, ImageFormat, Rgba, WindowAppearance, rgb, rgba};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, OnceLock};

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

/// 流派配色，名稱寫入設定檔。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Accent {
    #[default]
    Suimeng,
    Tieyi,
    Xuehe,
    Shenxiang,
    Suwen,
    Jiuling,
    Longyin,
    Xuanji,
    Chaoguang,
    Canglan,
    Hongyin,
}

/// 一個強調色的三種顏色。
struct Tones {
    /// 深色背景用（流派為圖標原色）。
    dark: u32,
    /// 淺色背景用，較深以維持文字與按鈕對比。
    light: u32,
    /// 副色，用於漸層與點綴。
    secondary: u32,
}

const fn tones(dark: u32, light: u32, secondary: u32) -> Tones {
    Tones {
        dark,
        light,
        secondary,
    }
}

impl Accent {
    pub const ALL: [Self; 11] = [
        Self::Suimeng,
        Self::Tieyi,
        Self::Xuehe,
        Self::Shenxiang,
        Self::Suwen,
        Self::Jiuling,
        Self::Longyin,
        Self::Xuanji,
        Self::Chaoguang,
        Self::Canglan,
        Self::Hongyin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Suimeng => "碎夢",
            Self::Tieyi => "鐵衣",
            Self::Xuehe => "血河",
            Self::Shenxiang => "神相",
            Self::Suwen => "素問",
            Self::Jiuling => "九靈",
            Self::Longyin => "龍吟",
            Self::Xuanji => "玄機",
            Self::Chaoguang => "潮光",
            Self::Canglan => "滄瀾",
            Self::Hongyin => "鴻音",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Suimeng => "suimeng",
            Self::Tieyi => "tieyi",
            Self::Xuehe => "xuehe",
            Self::Shenxiang => "shenxiang",
            Self::Suwen => "suwen",
            Self::Jiuling => "jiuling",
            Self::Longyin => "longyin",
            Self::Xuanji => "xuanji",
            Self::Chaoguang => "chaoguang",
            Self::Canglan => "canglan",
            Self::Hongyin => "hongyin",
        }
    }

    // 流派主色取自台服流派圖標；淺色版與副色為搭配色。
    fn tones(self) -> Tones {
        match self {
            Self::Suimeng => tones(0x93e3e5, 0x1f8a8f, 0x3b3f7a),
            Self::Tieyi => tones(0xfcc76d, 0xb7791f, 0x6b4a2b),
            Self::Xuehe => tones(0xfb6d5d, 0xc8352a, 0x8e2430),
            Self::Shenxiang => tones(0x2f66fb, 0x1f4fd1, 0xa9c4ff),
            Self::Suwen => tones(0xfdb4ac, 0xd45d79, 0x7fc9b5),
            Self::Jiuling => tones(0x9b5dfc, 0x6a2fd6, 0x3fb58a),
            Self::Longyin => tones(0x3acaa0, 0x168a68, 0x1f5e4e),
            Self::Xuanji => tones(0xf3e79d, 0xa8862a, 0x6b5236),
            Self::Chaoguang => tones(0x7fbfff, 0x2b7bc9, 0x2e5e8c),
            Self::Canglan => tones(0x533fe4, 0x3e2bc4, 0xb9c2f5),
            Self::Hongyin => tones(0xfacb0c, 0xb58a00, 0xb5532a),
        }
    }

    /// 流派圖標（已去背、置中成 256×256）。
    fn icon_png(self) -> &'static [u8] {
        match self {
            Self::Suimeng => include_bytes!("../assets/schools/suimeng.png"),
            Self::Tieyi => include_bytes!("../assets/schools/tieyi.png"),
            Self::Xuehe => include_bytes!("../assets/schools/xuehe.png"),
            Self::Shenxiang => include_bytes!("../assets/schools/shenxiang.png"),
            Self::Suwen => include_bytes!("../assets/schools/suwen.png"),
            Self::Jiuling => include_bytes!("../assets/schools/jiuling.png"),
            Self::Longyin => include_bytes!("../assets/schools/longyin.png"),
            Self::Xuanji => include_bytes!("../assets/schools/xuanji.png"),
            Self::Chaoguang => include_bytes!("../assets/schools/chaoguang.png"),
            Self::Canglan => include_bytes!("../assets/schools/canglan.png"),
            Self::Hongyin => include_bytes!("../assets/schools/hongyin.png"),
        }
    }

    pub fn icon(self) -> Arc<Image> {
        static ICONS: OnceLock<[Arc<Image>; Accent::ALL.len()]> = OnceLock::new();
        let icons = ICONS.get_or_init(|| {
            Self::ALL.map(|accent| {
                Arc::new(Image::from_bytes(
                    ImageFormat::Png,
                    accent.icon_png().to_vec(),
                ))
            })
        });
        icons[self as usize].clone()
    }
}

/// 一次繪製使用的所有顏色。
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub dark: bool,
    pub bg: Rgba,
    pub sidebar: Rgba,
    pub surface: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub on_accent: Rgba,
    pub secondary: Rgba,
    pub hover: Rgba,
    pub good: Rgba,
    pub good_soft: Rgba,
    pub warn: Rgba,
    pub warn_soft: Rgba,
    pub neutral_soft: Rgba,
}

fn soft(hex: u32, alpha: u32) -> Rgba {
    rgba((hex << 8) | alpha)
}

/// 0～1 的亮度，用來決定強調色上的文字要黑或白。
fn luminance(hex: u32) -> f32 {
    let channel = |shift: u32| ((hex >> shift) & 0xff) as f32 / 255.0;
    0.299 * channel(16) + 0.587 * channel(8) + 0.114 * channel(0)
}

/// 把 `hex` 以 `amount`（0～1）混進 `base`。
fn mix(base: u32, hex: u32, amount: f32) -> u32 {
    let channel = |value: u32, shift: u32| ((value >> shift) & 0xff) as f32;
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        let blended = channel(base, shift) * (1.0 - amount) + channel(hex, shift) * amount;
        out | ((blended.round() as u32) << shift)
    })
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
        let tones = accent.tones();
        let accent_hex = if dark { tones.dark } else { tones.light };
        let tint = 0.06;
        let (good, warn) = if dark {
            (0x62c48e, 0xe5a94f)
        } else {
            (0x2c8550, 0xb06d10)
        };
        // 霧化玻璃時背景半透明，讓系統的模糊效果透出來。
        let alpha = |opaque: u32, frosted: u32| if glass { frosted } else { opaque };
        if dark {
            let base = mix(0x14181a, tones.dark, tint * 0.25);
            Self {
                dark,
                bg: soft(base, alpha(0xff, 0xb8)),
                sidebar: soft(mix(0x1a1f22, tones.dark, tint * 0.3), alpha(0xff, 0x8c)),
                surface: soft(mix(0x20262a, tones.dark, tint * 0.2), alpha(0xff, 0xcc)),
                border: soft(0xffffff, 0x1c),
                text: rgb(0xe7ecee),
                muted: rgb(0x98a5ab),
                accent: rgb(accent_hex),
                accent_soft: soft(accent_hex, 0x2e),
                on_accent: rgb(if luminance(accent_hex) > 0.6 {
                    0x111518
                } else {
                    0xffffff
                }),
                secondary: rgb(tones.secondary),
                hover: soft(0xffffff, 0x0d),
                good: rgb(good),
                good_soft: soft(good, 0x26),
                warn: rgb(warn),
                warn_soft: soft(warn, 0x26),
                neutral_soft: soft(0xffffff, 0x10),
            }
        } else {
            let base = mix(0xf3f5f4, tones.secondary, tint);
            Self {
                dark,
                bg: soft(base, alpha(0xff, 0xb0)),
                sidebar: soft(
                    mix(0xe8edeb, tones.light, tint * 0.5 + 0.04),
                    alpha(0xff, 0x80),
                ),
                surface: soft(
                    mix(0xffffff, tones.secondary, tint * 0.3),
                    alpha(0xff, 0xd9),
                ),
                border: soft(0x000000, 0x14),
                text: rgb(0x1b2826),
                muted: rgb(0x5d6c69),
                accent: rgb(accent_hex),
                accent_soft: soft(accent_hex, 0x1f),
                on_accent: rgb(if luminance(accent_hex) > 0.6 {
                    0x111518
                } else {
                    0xffffff
                }),
                secondary: rgb(tones.secondary),
                hover: soft(0x000000, 0x0a),
                good: rgb(good),
                good_soft: soft(good, 0x1f),
                warn: rgb(warn),
                warn_soft: soft(warn, 0x1f),
                neutral_soft: soft(0x000000, 0x0c),
            }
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

    #[test]
    fn system_mode_follows_window_appearance() {
        let light = Palette::new(
            ThemeMode::System,
            Accent::Suimeng,
            WindowAppearance::Light,
            false,
        );
        let dark = Palette::new(
            ThemeMode::System,
            Accent::Suimeng,
            WindowAppearance::VibrantDark,
            false,
        );
        assert!(!light.dark && dark.dark);
        let forced = Palette::new(
            ThemeMode::Light,
            Accent::Suimeng,
            WindowAppearance::Dark,
            false,
        );
        assert!(!forced.dark, "淺色模式不受系統深色影響");
    }

    #[test]
    fn school_settings_round_trip() {
        for accent in Accent::ALL {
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
        for (index, accent) in Accent::ALL.into_iter().enumerate() {
            assert_eq!(accent as usize, index);
            assert!(accent.icon_png().starts_with(b"\x89PNG"));
        }
        let opaque = Palette::new(
            ThemeMode::Light,
            Accent::Suwen,
            WindowAppearance::Light,
            false,
        );
        let frosted = Palette::new(
            ThemeMode::Light,
            Accent::Suwen,
            WindowAppearance::Light,
            true,
        );
        assert_eq!(opaque.bg.a, 1.0);
        assert!(frosted.bg.a < 1.0 && frosted.surface.a < 1.0);
        assert_eq!(opaque.accent, rgb(0xd45d79), "素問淺色模式維持粉色");
    }
}
