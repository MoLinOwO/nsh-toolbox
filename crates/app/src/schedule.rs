//! 使用台北牆上時間判斷每個活動的預定執行、補跑及重試。
use crate::codes::Code;
use crate::summary::Summary;
use crate::theme::{Accent, ThemeMode};
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveTime, TimeDelta};
use nsh_benefits_core::{Site, WindowState, lottery::MAX_TICKETS, taipei};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub(crate) type Stamp = DateTime<FixedOffset>;

fn default_time() -> NaiveTime {
    NaiveTime::from_hms_opt(0, 10, 0).expect("有效的預設時間")
}

/// 每日任務：三個官網活動與 Discord 簽到。名稱與官網活動的 session 鍵相同。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Job {
    Vip,
    Official,
    Anniversary2026,
    Discord,
}

impl Job {
    pub const ALL: [Self; 4] = [
        Self::Vip,
        Self::Official,
        Self::Anniversary2026,
        Self::Discord,
    ];

    /// 對應的官網活動；Discord 簽到沒有。
    pub fn site(self) -> Option<Site> {
        match self {
            Self::Vip => Some(Site::Vip),
            Self::Official => Some(Site::Official),
            Self::Anniversary2026 => Some(Site::Anniversary2026),
            Self::Discord => None,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Vip => "vip",
            Self::Official => "official",
            Self::Anniversary2026 => "anniversary2026",
            Self::Discord => "discord",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Vip => "會員中心",
            Self::Official => "週三小確幸",
            Self::Anniversary2026 => "二週年活動",
            Self::Discord => "Discord 簽到",
        }
    }

    /// 臨時活動的開放狀態；常設活動與 Discord 永遠開放。
    pub fn window_state(self, now: Stamp) -> WindowState {
        self.site()
            .map_or(WindowState::Active, |site| site.window_state(now))
    }
}

/// 單一任務的每日排程。
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct Task {
    #[serde(rename = "site")]
    pub job: Job,
    #[serde(with = "hhmm")]
    pub time: NaiveTime,
    pub enabled: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(from = "RawSettings")]
pub(crate) struct Settings {
    /// 依 [`Job::ALL`] 順序，每個任務一筆。
    pub tasks: Vec<Task>,
    /// 全部排程的總開關；手動執行不受影響。
    pub paused: bool,
    pub autostart: bool,
    pub theme: ThemeMode,
    pub accent: Accent,
    pub follow_school: bool,
    /// 自動下載並安裝 GitHub Releases 的新版本。
    pub auto_update: bool,
    /// 二週年每日抽獎投入張數（1～5）。
    pub tickets: u64,
    /// 視窗使用霧化玻璃背景。
    pub glass: bool,
}

/// 讀檔用的格式，相容 0.3.0 以前三個活動共用一個 `time` 的設定檔。
#[derive(Deserialize)]
struct RawSettings {
    #[serde(default, deserialize_with = "hhmm::option")]
    time: Option<NaiveTime>,
    #[serde(default)]
    tasks: Vec<Task>,
    #[serde(default)]
    paused: bool,
    #[serde(default)]
    autostart: bool,
    #[serde(default)]
    theme: ThemeMode,
    #[serde(default, deserialize_with = "known_accent")]
    accent: Accent,
    #[serde(default)]
    follow_school: bool,
    #[serde(default = "enabled")]
    auto_update: bool,
    #[serde(default = "max_tickets")]
    tickets: u64,
    #[serde(default = "enabled")]
    glass: bool,
}

fn max_tickets() -> u64 {
    MAX_TICKETS
}

impl From<RawSettings> for Settings {
    fn from(raw: RawSettings) -> Self {
        let time = raw.time.unwrap_or_else(default_time);
        let tasks = Job::ALL
            .iter()
            .map(|&job| {
                raw.tasks
                    .iter()
                    .find(|task| task.job == job)
                    .copied()
                    .unwrap_or(Task {
                        job,
                        time,
                        // Discord 簽到需要使用者自行登入並同意風險，預設關閉。
                        enabled: job != Job::Discord,
                    })
            })
            .collect();
        Self {
            tasks,
            paused: raw.paused,
            autostart: raw.autostart,
            theme: raw.theme,
            accent: raw.accent,
            follow_school: raw.follow_school,
            auto_update: raw.auto_update,
            tickets: raw.tickets.clamp(1, MAX_TICKETS),
            glass: raw.glass,
        }
    }
}

impl Settings {
    pub fn task_mut(&mut self, job: Job) -> &mut Task {
        self.tasks
            .iter_mut()
            .find(|task| task.job == job)
            .expect("每個任務都有排程")
    }
}

fn enabled() -> bool {
    true
}

/// 已移除的主題（例如 0.3.x 的 Q版阮阮）讀成預設主題，不讓整份設定檔讀取失敗。
fn known_accent<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Accent, D::Error> {
    let value = serde_json::Value::deserialize(de)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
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

    pub fn option<'de, D: Deserializer<'de>>(de: D) -> Result<Option<NaiveTime>, D::Error> {
        deserialize(de).map(Some)
    }
}

impl Default for Settings {
    fn default() -> Self {
        RawSettings {
            time: None,
            tasks: Vec::new(),
            paused: false,
            autostart: false,
            theme: ThemeMode::System,
            accent: Accent::default(),
            follow_school: false,
            auto_update: true,
            tickets: MAX_TICKETS,
            glass: true,
        }
        .into()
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

/// 單一活動的執行紀錄。
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct TaskHistory {
    pub last: Option<Attempt>,
    pub success_day: Option<NaiveDate>,
    pub binding_day: Option<NaiveDate>,
    /// 最近一次完成時的領取摘要。
    #[serde(default)]
    pub summary: Vec<Summary>,
}

static NEVER_RUN: TaskHistory = TaskHistory {
    last: None,
    success_day: None,
    binding_day: None,
    summary: Vec::new(),
};

#[derive(Default, Serialize, Deserialize)]
#[serde(from = "RawHistory")]
pub(crate) struct History {
    pub tasks: BTreeMap<Job, TaskHistory>,
    /// 最近一次從粉專讀到的兌換碼。
    pub code: Option<Code>,
}

/// 讀檔用的格式，相容 0.3.0 以前所有活動共用一筆紀錄的狀態檔。
#[derive(Deserialize)]
struct RawHistory {
    #[serde(default)]
    tasks: Option<BTreeMap<Job, TaskHistory>>,
    #[serde(default)]
    last: Option<Attempt>,
    #[serde(default)]
    success_day: Option<NaiveDate>,
    #[serde(default)]
    binding_day: Option<NaiveDate>,
    #[serde(default)]
    code: Option<Code>,
}

impl From<RawHistory> for History {
    fn from(raw: RawHistory) -> Self {
        let tasks = raw.tasks.unwrap_or_else(|| {
            let shared = TaskHistory {
                last: raw.last,
                success_day: raw.success_day,
                binding_day: raw.binding_day,
                summary: Vec::new(),
            };
            Job::ALL
                .iter()
                .filter(|job| job.site().is_some())
                .map(|&job| (job, shared.clone()))
                .collect()
        });
        Self {
            tasks,
            code: raw.code,
        }
    }
}

impl History {
    pub fn task(&self, job: Job) -> &TaskHistory {
        self.tasks.get(&job).unwrap_or(&NEVER_RUN)
    }
}

/// 單一活動的下次執行時間；停用或全部暫停時為 `None`。
pub(crate) fn next(
    now: Stamp,
    task: &Task,
    paused: bool,
    history: &TaskHistory,
    catch_up: bool,
) -> Option<Stamp> {
    if paused || !task.enabled {
        return None;
    }
    let now = now.with_timezone(&taipei());
    let day = now.date_naive();
    let scheduled = day
        .and_time(task.time)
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
    fn task() -> Task {
        Settings::default().tasks[0]
    }
    #[test]
    fn startup_schedule_cutoff_and_pause() {
        let mut task = task();
        let history = TaskHistory::default();
        for (now, wake, want) in [
            ("00:02", true, "00:02"),
            ("00:02", false, "00:10"),
            ("10:00", true, "10:00"),
        ] {
            assert_eq!(next(at(now), &task, false, &history, wake), Some(at(want)));
        }
        assert_eq!(
            next(at("15:30"), &task, false, &history, true),
            Some(at("00:10") + TimeDelta::days(1))
        );
        assert_eq!(next(at("09:30"), &task, true, &history, true), None);
        task.enabled = false;
        assert_eq!(next(at("09:30"), &task, false, &history, true), None);
    }
    #[test]
    fn failures_retry_before_deadline_and_terminal_days_survive_restart() {
        let task = task();
        let mut history = TaskHistory {
            last: Some(Attempt {
                started: at("14:40"),
                ended: at("14:41"),
                kind: ResultKind::Failed,
                message: String::new(),
            }),
            ..Default::default()
        };
        assert_eq!(
            next(at("14:45"), &task, false, &history, true),
            Some(at("15:11"))
        );
        let tomorrow = Some(at("00:10") + TimeDelta::days(1));
        assert_eq!(next(at("15:30"), &task, false, &history, true), tomorrow);
        history.binding_day = Some(at("00:00").date_naive());
        assert_eq!(next(at("10:00"), &task, false, &history, true), tomorrow);
        history.binding_day = None;
        history.success_day = Some(at("00:00").date_naive());
        assert_eq!(next(at("10:00"), &task, false, &history, true), tomorrow);
    }
    #[test]
    fn retired_accents_preserve_other_settings() {
        for name in [
            "xuehepuppy",
            "ruanruan",
            "jade",
            "indigo",
            "crimson",
            "amber",
            "wisteria",
            "ink",
        ] {
            let settings: Settings = serde_json::from_value(serde_json::json!({
                "accent": name, "theme": "dark", "glass": false, "time": "08:30", "paused": true
            }))
            .expect("舊版設定檔");
            assert_eq!(
                (settings.theme, settings.accent),
                (ThemeMode::Dark, Accent::default())
            );
            assert!(settings.paused && !settings.glass);
            assert_eq!(settings.tasks[0].time.format("%H:%M").to_string(), "08:30");
        }
    }

    #[test]
    fn older_files_migrate_to_one_schedule_per_site() {
        let old: Settings =
            serde_json::from_str(r#"{"time":"08:30","paused":false,"autostart":true}"#)
                .expect("舊版設定檔");
        assert!(old.autostart && old.auto_update);
        assert_eq!(old.tickets, MAX_TICKETS, "舊設定預設投入 5 張");
        assert_eq!(
            (old.theme, old.accent),
            (ThemeMode::System, Accent::default())
        );
        assert_eq!(old.tasks.len(), Job::ALL.len());
        assert!(
            old.tasks
                .iter()
                .all(|t| t.enabled == (t.job != Job::Discord)
                    && t.time.format("%H:%M").to_string() == "08:30")
        );

        let mut settings = old;
        settings.task_mut(Job::Official).enabled = false;
        let text = serde_json::to_string(&settings).expect("序列化");
        assert!(
            text.contains(r#""site":"official""#),
            "沿用 0.3.1 的欄位名稱"
        );
        let again: Settings = serde_json::from_str(&text).expect("新版設定檔");
        assert!(
            again
                .tasks
                .iter()
                .any(|t| t.job == Job::Official && !t.enabled)
        );
        let v031: Settings =
            serde_json::from_str(r#"{"tasks":[{"site":"vip","time":"09:30","enabled":true}]}"#)
                .expect("0.3.1 設定檔");
        assert!(
            v031.tasks
                .iter()
                .any(|t| t.job == Job::Discord && !t.enabled)
        );
        let clamped: Settings = serde_json::from_str(r#"{"tickets":9}"#).expect("張數超出範圍");
        assert_eq!(clamped.tickets, MAX_TICKETS);
        let day = at("00:00").date_naive();
        let history: History =
            serde_json::from_str(&format!(r#"{{"success_day":"{day}"}}"#)).expect("舊版狀態檔");
        assert!(
            Job::ALL.iter().all(|&job| {
                (history.task(job).success_day == Some(day)) == (job != Job::Discord)
            })
        );
    }
}
