//! 介面主題：淺色、深色或跟隨系統，搭配強調色（基本色、台服流派、特殊主題）與霧化玻璃。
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

/// 強調色分組。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Basic,
    School,
    Special,
}

impl Group {
    pub const ALL: [Self; 3] = [Self::School, Self::Special, Self::Basic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Basic => "基本色",
            Self::School => "流派",
            Self::Special => "特殊主題",
        }
    }
}

/// 強調色。名稱寫進設定檔，既有的六個基本色名稱不可更改。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Accent {
    #[default]
    Jade,
    Indigo,
    Crimson,
    Amber,
    Wisteria,
    Ink,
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
    XuehePuppy,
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
    pub const ALL: [Self; 18] = [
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
        Self::XuehePuppy,
        Self::Jade,
        Self::Indigo,
        Self::Crimson,
        Self::Amber,
        Self::Wisteria,
        Self::Ink,
    ];

    pub fn group(self) -> Group {
        match self {
            Self::Jade
            | Self::Indigo
            | Self::Crimson
            | Self::Amber
            | Self::Wisteria
            | Self::Ink => Group::Basic,
            Self::XuehePuppy => Group::Special,
            _ => Group::School,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jade => "青竹",
            Self::Indigo => "靛藍",
            Self::Crimson => "朱紅",
            Self::Amber => "琥珀",
            Self::Wisteria => "紫藤",
            Self::Ink => "墨色",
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
            Self::XuehePuppy => "血河小狗",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Jade => "jade",
            Self::Indigo => "indigo",
            Self::Crimson => "crimson",
            Self::Amber => "amber",
            Self::Wisteria => "wisteria",
            Self::Ink => "ink",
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
            Self::XuehePuppy => "xuehepuppy",
        }
    }

    // 流派主色取自台服流派圖標；淺色版與副色為搭配色。
    fn tones(self) -> Tones {
        match self {
            Self::Jade => tones(0x4cbfaa, 0x1f7a6d, 0x9be0d2),
            Self::Indigo => tones(0x84a0ec, 0x3456a8, 0xc3d1f6),
            Self::Crimson => tones(0xec8585, 0xb23a3a, 0xf5c2c2),
            Self::Amber => tones(0xe6ad4c, 0x9a5f0c, 0xf3d6a5),
            Self::Wisteria => tones(0xbc9be6, 0x7a4fa3, 0xddcdf2),
            Self::Ink => tones(0xcfd6da, 0x2f3a40, 0x8a969c),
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
            Self::XuehePuppy => tones(0xe8584f, 0xb8261f, 0xfff4e6),
        }
    }

    /// 流派圖標（已去背、置中成 256×256）。
    fn icon_png(self) -> Option<&'static [u8]> {
        Some(match self {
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
            _ => return None,
        })
    }

    /// 流派圖標；基本色與特殊主題沒有。
    pub fn icon(self) -> Option<Arc<Image>> {
        static ICONS: OnceLock<Vec<Option<Arc<Image>>>> = OnceLock::new();
        let index = Self::ALL.iter().position(|a| *a == self)?;
        ICONS.get_or_init(|| {
            Self::ALL
                .iter()
                .map(|accent| accent.icon_png().map(png))
                .collect()
        })[index]
            .clone()
    }
}

fn png(bytes: &'static [u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}

/// 血河小狗主題放在視窗各處的小狗（取自台服官方宣傳圖，已去背）。
pub(crate) fn puppies() -> &'static [Arc<Image>] {
    static PUPPIES: OnceLock<Vec<Arc<Image>>> = OnceLock::new();
    PUPPIES.get_or_init(|| {
        [
            include_bytes!("../assets/puppy/sunglasses.png").as_slice(),
            include_bytes!("../assets/puppy/sword_jump.png"),
            include_bytes!("../assets/puppy/sword_cape.png"),
            include_bytes!("../assets/puppy/green_robe.png"),
            include_bytes!("../assets/puppy/sitting_big.png"),
            include_bytes!("../assets/puppy/hug.png"),
            include_bytes!("../assets/puppy/plush.png"),
        ]
        .into_iter()
        .map(png)
        .collect()
    })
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
        // 特殊主題的背景帶一點主題色；其他主題只淡淡透出主色。
        let tint = if accent.group() == Group::Special {
            0.55
        } else {
            0.06
        };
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
            Accent::Jade,
            WindowAppearance::Light,
            false,
        );
        let dark = Palette::new(
            ThemeMode::System,
            Accent::Jade,
            WindowAppearance::VibrantDark,
            false,
        );
        assert!(!light.dark && dark.dark);
        let forced = Palette::new(
            ThemeMode::Light,
            Accent::Jade,
            WindowAppearance::Dark,
            false,
        );
        assert!(!forced.dark, "淺色模式不受系統深色影響");
    }

    #[test]
    fn settings_names_round_trip_and_old_names_stay() {
        for accent in Accent::ALL {
            let text = serde_json::to_string(&accent).expect("序列化");
            assert_eq!(text, format!("\"{}\"", accent.key()));
            assert_eq!(serde_json::from_str::<Accent>(&text).ok(), Some(accent));
        }
        // 0.3 以前的設定檔使用這些名稱。
        for old in ["jade", "indigo", "crimson", "amber", "wisteria", "ink"] {
            assert!(serde_json::from_str::<Accent>(&format!("\"{old}\"")).is_ok());
        }
        assert_eq!(
            serde_json::to_string(&ThemeMode::System).ok().as_deref(),
            Some("\"system\"")
        );
    }

    #[test]
    fn groups_and_glass() {
        let schools = Accent::ALL
            .iter()
            .filter(|a| a.group() == Group::School)
            .count();
        assert_eq!(schools, 11);
        assert!(
            Accent::ALL
                .iter()
                .filter(|a| a.group() == Group::School)
                .all(|a| a.icon().is_some())
        );
        assert_eq!(puppies().len(), 7);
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
