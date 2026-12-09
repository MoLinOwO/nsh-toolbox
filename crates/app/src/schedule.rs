//! 使用台北牆上時間判斷預定執行、補跑及重試。
use crate::summary::Summary;
use crate::theme::{Accent, ThemeMode};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, TimeDelta};
use nsh_benefits_core::taipei;
use serde::{Deserialize, Serialize};

pub(crate) type Stamp = DateTime<FixedOffset>;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Settings {
    #[serde(with = "hhmm")]
    pub time: NaiveTime,
    pub paused: bool,
    pub autostart: bool,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default)]
    pub accent: Accent,
    /// 自動下載並安裝 GitHub Releases 的新版本。
    #[serde(default = "enabled")]
    pub auto_update: bool,
}

fn enabled() -> bool {
    true
}

mod hhmm {
    use chrono::NaiveTime;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(time: &NaiveTime, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&time.format("%H:%M").to_string())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> Result<NaiveTime, D::Error> {
        let text = String::deserialize(de)?;
        let time = NaiveTime::parse_from_str(&text, "%H:%M").map_err(D::Error::custom)?;
        if time.format("%H:%M").to_string() != text {
            return Err(D::Error::custom("時間必須為 HH:MM"));
        }
        Ok(time)
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            time: NaiveTime::from_hms_opt(0, 10, 0).expect("有效的預設時間"),
            paused: false,
            autostart: false,
            theme: ThemeMode::System,
            accent: Accent::Jade,
            auto_update: true,
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum ResultKind {
    Done,
    Failed,
    NeedsBinding,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Attempt {
    pub started: Stamp,
    pub ended: Stamp,
    pub kind: ResultKind,
    pub message: String,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct History {
    pub last: Option<Attempt>,
    pub success_day: Option<NaiveDate>,
    pub binding_day: Option<NaiveDate>,
    /// 最近一次完成時各活動的摘要。
    #[serde(default)]
    pub today: Vec<Summary>,
}

pub(crate) fn next(
    now: Stamp,
    settings: &Settings,
    history: &History,
    catch_up: bool,
) -> Option<Stamp> {
    if settings.paused {
        return None;
    }
    let now = now.with_timezone(&taipei());
    let day = now.date_naive();
    let scheduled = day
        .and_time(settings.time)
        .and_local_timezone(taipei())
        .single()?;
    let tomorrow = scheduled.checked_add_signed(TimeDelta::days(1))?;
    let cutoff = day
        .and_hms_opt(15, 30, 0)?
        .and_local_timezone(taipei())
        .single()?;
    if history.success_day == Some(day) || history.binding_day == Some(day) {
        return Some(tomorrow);
    }
    if let Some(last) = &history.last
        && last.started.with_timezone(&taipei()).date_naive() == day
        && last.kind == ResultKind::Failed
    {
        let retry = (last.ended + TimeDelta::minutes(30)).max(now);
        return Some(if retry < cutoff { retry } else { tomorrow });
    }
    if now < cutoff && catch_up {
        return Some(now);
    }
    if now <= scheduled {
        return Some(scheduled);
    }
    // 輪詢可能略晚於設定時間；下午的排程僅在該分鐘內執行。
    Some(if now < cutoff || now - scheduled < TimeDelta::minutes(1) {
        now
    } else {
        tomorrow
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(s: &str) -> Stamp {
        DateTime::parse_from_rfc3339(&format!("2026-12-10T{s}:00+08:00")).expect("測試時間")
    }
    #[test]
    fn startup_schedule_cutoff_and_pause() {
        let mut settings = Settings::default();
        let history = History::default();
        for (now, wake, want) in [
            ("00:02", true, "00:02"),
            ("00:02", false, "00:10"),
            ("10:00", true, "10:00"),
        ] {
            assert_eq!(next(at(now), &settings, &history, wake), Some(at(want)));
        }
        assert_eq!(
            next(at("15:30"), &settings, &history, true),
            Some(at("00:10") + TimeDelta::days(1))
        );
        settings.paused = true;
        assert_eq!(next(at("09:30"), &settings, &history, true), None);
    }
    #[test]
    fn failures_retry_before_deadline_and_terminal_days_survive_restart() {
        let settings = Settings::default();
        let mut history = History {
            last: Some(Attempt {
                started: at("14:40"),
                ended: at("14:41"),
                kind: ResultKind::Failed,
                message: String::new(),
            }),
            ..Default::default()
        };
        assert_eq!(
            next(at("14:45"), &settings, &history, true),
            Some(at("15:11"))
        );
        let tomorrow = Some(at("00:10") + TimeDelta::days(1));
        assert_eq!(next(at("15:30"), &settings, &history, true), tomorrow);
        history.binding_day = Some(at("00:00").date_naive());
        assert_eq!(next(at("10:00"), &settings, &history, true), tomorrow);
        history.binding_day = None;
        history.success_day = Some(at("00:00").date_naive());
        assert_eq!(next(at("10:00"), &settings, &history, true), tomorrow);
    }
    #[test]
    fn older_settings_files_still_load() {
        let old: Settings =
            serde_json::from_str(r#"{"time":"00:10","paused":false,"autostart":true}"#)
                .expect("舊版設定檔");
        assert!(old.autostart && old.auto_update);
        assert_eq!((old.theme, old.accent), (ThemeMode::System, Accent::Jade));
    }
}
