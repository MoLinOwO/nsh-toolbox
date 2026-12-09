//! 介面主題：淺色、深色或跟隨系統，搭配可選的強調色。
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

/// 強調色。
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
}

impl Accent {
    pub const ALL: [Self; 6] = [
        Self::Jade,
        Self::Indigo,
        Self::Crimson,
        Self::Amber,
        Self::Wisteria,
        Self::Ink,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Jade => "青竹",
            Self::Indigo => "靛藍",
            Self::Crimson => "朱紅",
            Self::Amber => "琥珀",
            Self::Wisteria => "紫藤",
            Self::Ink => "墨色",
        }
    }

    /// 淺色與深色背景各自使用的色票，深色版較亮以維持對比。
    fn hex(self, dark: bool) -> u32 {
        match (self, dark) {
            (Self::Jade, false) => 0x1f7a6d,
            (Self::Jade, true) => 0x4cbfaa,
            (Self::Indigo, false) => 0x3456a8,
            (Self::Indigo, true) => 0x84a0ec,
            (Self::Crimson, false) => 0xb23a3a,
            (Self::Crimson, true) => 0xec8585,
            (Self::Amber, false) => 0x9a5f0c,
            (Self::Amber, true) => 0xe6ad4c,
            (Self::Wisteria, false) => 0x7a4fa3,
            (Self::Wisteria, true) => 0xbc9be6,
            (Self::Ink, false) => 0x2f3a40,
            (Self::Ink, true) => 0xcfd6da,
        }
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

impl Palette {
    pub fn new(mode: ThemeMode, accent: Accent, appearance: WindowAppearance) -> Self {
        let dark = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };
        let accent_hex = accent.hex(dark);
        let (good, warn) = if dark {
            (0x62c48e, 0xe5a94f)
        } else {
            (0x2c8550, 0xb06d10)
        };
        if dark {
            Self {
                dark,
                bg: rgb(0x14181a),
                sidebar: rgb(0x1a1f22),
                surface: rgb(0x20262a),
                border: rgb(0x2f383d),
                text: rgb(0xe7ecee),
                muted: rgb(0x98a5ab),
                accent: rgb(accent_hex),
                accent_soft: soft(accent_hex, 0x2e),
                on_accent: rgb(0x111518),
                hover: soft(0xffffff, 0x0d),
                good: rgb(good),
                good_soft: soft(good, 0x26),
                warn: rgb(warn),
                warn_soft: soft(warn, 0x26),
                neutral_soft: soft(0xffffff, 0x10),
            }
        } else {
            Self {
                dark,
                bg: rgb(0xf3f5f4),
                sidebar: rgb(0xe8edeb),
                surface: rgb(0xffffff),
                border: rgb(0xdbe2df),
                text: rgb(0x1b2826),
                muted: rgb(0x5d6c69),
                accent: rgb(accent_hex),
                accent_soft: soft(accent_hex, 0x1f),
                on_accent: rgb(0xffffff),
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
        rgb(accent.hex(self.dark))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_mode_follows_window_appearance() {
        let light = Palette::new(ThemeMode::System, Accent::Jade, WindowAppearance::Light);
        let dark = Palette::new(
            ThemeMode::System,
            Accent::Jade,
            WindowAppearance::VibrantDark,
        );
        assert!(!light.dark && dark.dark);
        let forced = Palette::new(ThemeMode::Light, Accent::Jade, WindowAppearance::Dark);
        assert!(!forced.dark, "淺色模式不受系統深色影響");
    }

    #[test]
    fn settings_names_round_trip() {
        for accent in Accent::ALL {
            let text = serde_json::to_string(&accent).expect("序列化");
            assert_eq!(serde_json::from_str::<Accent>(&text).ok(), Some(accent));
        }
        assert_eq!(
            serde_json::to_string(&ThemeMode::System).ok().as_deref(),
            Some("\"system\"")
        );
    }
}
