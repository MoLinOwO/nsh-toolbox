//! 支援的活動網站與臨時活動的開放期間。

use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};

use crate::clock::fixed;
use crate::error::{Error, Result};

/// 活動 API 根網址。
pub const API: &str = "https://api.swordofjustice.com";

/// 支援的活動網站。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Site {
    /// 會員中心。
    Vip,
    /// 週三小確幸簽到。
    Official,
    /// 二週年活動（臨時）。
    Anniversary2026,
}

/// 臨時活動相對於目前時間的狀態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    /// 尚未開始。
    NotStarted,
    /// 開放中。
    Active,
    /// 領獎期限已結束。
    Expired,
}

impl Site {
    /// 所有網站，依處理順序排列。
    pub const ALL: [Site; 3] = [Site::Vip, Site::Official, Site::Anniversary2026];

    /// session 檔與指令列使用的名稱。
    pub fn key(self) -> &'static str {
        match self {
            Site::Vip => "vip",
            Site::Official => "official",
            Site::Anniversary2026 => "anniversary2026",
        }
    }

    /// 顯示名稱。
    pub fn label(self) -> &'static str {
        match self {
            Site::Vip => "會員中心 (viphmt)",
            Site::Official => "週三小確幸 (officialwebfast)",
            Site::Anniversary2026 => "二週年預約／任務獎勵（臨時）",
        }
    }

    /// 活動頁網址。
    pub fn page(self) -> &'static str {
        match self {
            Site::Vip => "https://www.swordofjustice.com/h5/20260424/vip/index.html#/",
            Site::Official => "https://www.swordofjustice.com/h5/20260722/officialwebfasthmt/#/",
            Site::Anniversary2026 => "https://www.swordofjustice.com/h5/20261030/yyhdzh-cht/#/",
        }
    }

    /// 簽發 account token 時使用的 activityName。
    pub fn activity(self) -> &'static str {
        match self {
            Site::Vip => "nshm_viphmt_20260424",
            Site::Official => "nshm_offwebfast2_20260730",
            Site::Anniversary2026 => "nshhmt_yyhd_20261030",
        }
    }

    /// 活動 API 的根路徑。
    pub fn api_base(self) -> &'static str {
        match self {
            Site::Vip => "https://api.swordofjustice.com/nshm-hmt-vip-center-server",
            Site::Official => "https://api.swordofjustice.com/nshm-nshna-officialwebfast-2026",
            Site::Anniversary2026 => "https://api.swordofjustice.com/nshm-nshhmt-yyhd-20261030",
        }
    }

    /// 檢查 session 是否有效的唯讀路徑。
    pub fn probe(self) -> &'static str {
        match self {
            Site::Vip => "/activity/home-page",
            Site::Official => "/front/home/data",
            Site::Anniversary2026 => "/user-info?lang=zh_hant",
        }
    }

    /// 站點必要的額外 header；official 缺 area 會回 code 20002。
    pub fn extra_headers(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Site::Official => &[("area", "hmt")],
            Site::Vip | Site::Anniversary2026 => &[],
        }
    }

    /// 是否為有開放期限的臨時活動。
    pub fn is_temporary(self) -> bool {
        self.window().is_some()
    }

    // 規則未明示時區，採台北時間；上限不含該時刻。
    fn window(self) -> Option<(&'static str, &'static str)> {
        match self {
            Site::Anniversary2026 => {
                Some(("2026-10-30T08:00:00+08:00", "2027-01-16T00:00:00+08:00"))
            }
            Site::Vip | Site::Official => None,
        }
    }

    /// 臨時活動在 `now` 的開放狀態；常設活動永遠開放。
    pub fn window_state(self, now: DateTime<FixedOffset>) -> WindowState {
        match self.window() {
            Some((start, _)) if now < fixed(start) => WindowState::NotStarted,
            Some((_, end)) if now >= fixed(end) => WindowState::Expired,
            _ => WindowState::Active,
        }
    }

    /// 活動未開放時停止任何連線。
    ///
    /// # Errors
    ///
    /// 活動尚未開始或已過領獎期限時回傳 [`Error::Stop`]。
    pub fn require_active(self, now: DateTime<FixedOffset>) -> Result<()> {
        match self.window_state(now) {
            WindowState::Active => Ok(()),
            WindowState::NotStarted => Err(Error::stop(format!(
                "{} 尚未開始，停止連線與操作",
                self.label()
            ))),
            WindowState::Expired => Err(Error::stop(format!(
                "{} 領獎期限已結束，停止連線與操作",
                self.label()
            ))),
        }
    }
}

impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

impl FromStr for Site {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self> {
        Site::ALL
            .into_iter()
            .find(|site| site.key() == value)
            .ok_or_else(|| Error::stop(format!("未知的站點 {value}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_window_boundaries_are_start_inclusive_end_exclusive() {
        let site = Site::Anniversary2026;
        assert_eq!(
            site.window_state(fixed("2026-10-30T07:59:59+08:00")),
            WindowState::NotStarted
        );
        assert_eq!(
            site.window_state(fixed("2026-10-30T00:00:00Z")),
            WindowState::Active
        );
        assert_eq!(
            site.window_state(fixed("2027-01-15T23:59:59+08:00")),
            WindowState::Active
        );
        assert_eq!(
            site.window_state(fixed("2027-01-15T16:00:00Z")),
            WindowState::Expired
        );
        assert!(
            Site::Vip
                .require_active(fixed("2030-01-01T00:00:00+08:00"))
                .is_ok()
        );
    }

    #[test]
    fn keys_round_trip() {
        for site in Site::ALL {
            assert_eq!(site.key().parse::<Site>().ok(), Some(site), "site {site:?}");
        }
    }
}
