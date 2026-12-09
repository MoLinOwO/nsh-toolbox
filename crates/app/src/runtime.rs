//! 視窗與匣選單共用同一個背景工作者：綁定、每日流程與自動更新依序執行，不會同時進行。
use crate::{
    binding,
    schedule::{self, Attempt, History, ResultKind, Settings},
    storage::{self, Paths},
    summary::{self, Tone},
    theme::{Accent, ThemeMode},
    updater,
};
use anyhow::Result;
use chrono::{DateTime, FixedOffset, TimeDelta};
use nsh_benefits_core::{
    Client, Clock, Site, Store, SystemClock,
    daily::{self, Outcome},
    default_store_path, expires_at, taipei,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// 紀錄頁保留的行數。
pub(crate) const LOG_LINES: usize = 200;
/// 自動檢查更新的間隔；失敗時改為一小時後再試。
const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 3600);
const UPDATE_RETRY: Duration = Duration::from_secs(3600);
/// 開機後稍等網路就緒再檢查更新。
const UPDATE_FIRST_CHECK: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Run,
    Bind,
    Pause,
    Autostart,
    AutoUpdate,
    HourUp,
    HourDown,
    MinuteUp,
    MinuteDown,
    Theme(ThemeMode),
    Accent(Accent),
    CheckUpdate,
    InstallUpdate,
}

/// 更新檢查與安裝的狀態。
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(String),
    Installing(String),
    Failed(String),
}

/// 帳號卡片顯示的資料；憑證本身不會進入介面。
pub(crate) struct Account {
    pub role: Option<String>,
    pub server: Option<String>,
    pub expires: Option<DateTime<FixedOffset>>,
    pub sites: Vec<(&'static str, bool)>,
    pub error: Option<String>,
}

pub(crate) struct Model {
    pub settings: Settings,
    pub history: History,
    pub lines: Vec<String>,
    pub account: Account,
    pub notice: String,
    pub busy: bool,
    pub revision: u64,
    pub update: UpdateState,
    /// 更新完成、新版本已啟動，介面應結束。
    pub exit: bool,
    manual: bool,
    bind: bool,
    stop: bool,
    blocked: bool,
    check_update: bool,
    install_update: bool,
    next_update_check: Instant,
    pending: Option<updater::Available>,
}

pub(crate) struct Runtime {
    pub paths: Paths,
    store: PathBuf,
    model: Mutex<Model>,
    wake: Condvar,
}

fn short_name(site: Site) -> &'static str {
    match site {
        Site::Vip => "會員中心",
        Site::Official => "週三小確幸",
        Site::Anniversary2026 => "二週年活動",
    }
}

fn account(path: &Path) -> Account {
    let sites = |store: Option<&Store>| {
        Site::ALL
            .iter()
            .map(|site| {
                let saved = store
                    .and_then(|s| s.get(*site))
                    .is_some_and(|s| !s.account_token.is_empty());
                (short_name(*site), saved)
            })
            .collect()
    };
    let store = match Store::load(path) {
        Ok(store) => store,
        Err(_) => {
            return Account {
                role: None,
                server: None,
                expires: None,
                sites: sites(None),
                error: Some("無法讀取帳號資料，請檢查 session 檔格式與權限".into()),
            };
        }
    };
    let role = store
        .role_source(None, SystemClock.now())
        .map(|(_, s)| s)
        .or_else(|| store.iter().next().map(|(_, s)| s));
    Account {
        role: role.and_then(|s| s.role_name.clone()),
        server: role.and_then(|s| s.server_id.clone()),
        expires: role
            .and_then(|s| {
                s.role_info_token
                    .as_deref()
                    .and_then(expires_at)
                    .or(s.role_info_exp)
            })
            .and_then(chrono::DateTime::from_timestamp_secs)
            .map(|d| d.with_timezone(&taipei())),
        sites: sites(Some(&store)),
        error: None,
    }
}

impl Runtime {
    pub fn load(paths: Paths) -> Result<Arc<Self>> {
        Self::with_store(paths, default_store_path())
    }
    fn with_store(paths: Paths, store: PathBuf) -> Result<Arc<Self>> {
        let settings = storage::read(&paths.config)?;
        let history = storage::read(&paths.state)?;
        let lines = storage::tail(&paths.log, LOG_LINES)?;

        let model = Model {
            settings,
            history,
            lines,
            account: account(&store),
            notice: String::new(),
            busy: false,
            manual: false,
            bind: false,
            stop: false,
            blocked: false,
            revision: 0,
            update: UpdateState::Idle,
            exit: false,
            check_update: false,
            install_update: false,
            next_update_check: Instant::now() + UPDATE_FIRST_CHECK,
            pending: None,
        };
        Ok(Arc::new(Self {
            paths,
            store,
            model: Mutex::new(model),
            wake: Condvar::new(),
        }))
    }
    pub fn model(&self) -> MutexGuard<'_, Model> {
        self.model.lock().expect("桌面狀態鎖遭破壞")
    }
    pub fn act(&self, action: Action) {
        let mut m = self.model();
        let result = match action {
            Action::Run | Action::Bind if m.blocked => {
                Err(anyhow::anyhow!("請先修復狀態檔，再重新啟動"))
            }
            Action::Run if m.busy || m.manual => Ok(()),
            Action::Run => {
                m.manual = true;
                Ok(())
            }
            Action::Bind if m.busy || m.bind => Ok(()),
            Action::Bind => {
                m.bind = true;
                Ok(())
            }
            Action::CheckUpdate => {
                m.check_update = true;
                Ok(())
            }
            Action::InstallUpdate if m.pending.is_some() => {
                m.install_update = true;
                Ok(())
            }
            Action::InstallUpdate => Ok(()),
            _ => self.change(&mut m, action),
        };
        m.notice = result.err().map(|e| format!("{e:#}")).unwrap_or_default();
        m.revision += 1;
        self.wake.notify_one();
    }
    fn change(&self, m: &mut Model, action: Action) -> Result<()> {
        let mut s = m.settings.clone();
        let shift = |s: &mut Settings, minutes: i64| {
            s.time = s.time.overflowing_add_signed(TimeDelta::minutes(minutes)).0;
        };
        match action {
            Action::Pause => s.paused = !s.paused,
            Action::AutoUpdate => s.auto_update = !s.auto_update,
            Action::Autostart => {
                s.autostart = !s.autostart;
                storage::autostart(s.autostart)?;
            }
            Action::HourUp => shift(&mut s, 60),
            Action::HourDown => shift(&mut s, -60),
            Action::MinuteUp => shift(&mut s, 5),
            Action::MinuteDown => shift(&mut s, -5),
            Action::Theme(theme) => s.theme = theme,
            Action::Accent(accent) => s.accent = accent,
            _ => unreachable!("只有設定操作會進入此處"),
        }
        if let Err(e) = storage::save(&self.paths.config, &s) {
            if matches!(action, Action::Autostart) {
                storage::autostart(m.settings.autostart)?;
            }
            return Err(e);
        }
        m.settings = s;
        Ok(())
    }
    pub fn stop(&self) {
        self.model().stop = true;
        self.wake.notify_one();
    }
    pub fn work(&self) {
        let mut previous = None;
        let mut m = self.model();
        loop {
            if m.stop {
                return;
            }
            let now = SystemClock.now();
            let catch_up = previous.is_none_or(|t| now - t > TimeDelta::seconds(10));
            previous = Some(now);
            if m.bind {
                m.busy = true;
                m.bind = false;
                m.revision += 1;
                drop(m);
                self.bind();
                m = self.model();
                continue;
            }
            if !m.blocked
                && (m.manual
                    || schedule::next(now, &m.settings, &m.history, catch_up)
                        .is_some_and(|t| t <= now))
            {
                m.busy = true;
                m.manual = false;
                m.revision += 1;
                drop(m);
                self.execute(&Client::live());
                m = self.model();
                continue;
            }
            if m.check_update
                || m.install_update
                || (m.settings.auto_update && Instant::now() >= m.next_update_check)
            {
                m.busy = true;
                m.revision += 1;
                drop(m);
                self.update();
                m = self.model();
                continue;
            }
            m = self
                .wake
                .wait_timeout(m, Duration::from_secs(2))
                .expect("排程鎖遭破壞")
                .0;
        }
    }
    fn line(&self, line: &str) {
        let line = format!(
            "{}  {}",
            SystemClock.now().format("%m-%d %H:%M:%S"),
            line.chars().take(1000).collect::<String>()
        );
        let error = storage::append(&self.paths.log, &line).err();
        let mut m = self.model();
        if let Some(e) = error {
            m.notice = format!("寫入紀錄失敗：{e}");
        }
        if m.lines.len() >= LOG_LINES {
            m.lines.remove(0);
        }
        m.lines.push(line);
        m.revision += 1;
    }
    /// 檢查並依設定安裝新版本；成功時啟動新版並要求介面結束。
    fn update(&self) {
        let (install, auto, pending) = {
            let mut m = self.model();
            let install = m.install_update;
            m.install_update = false;
            m.check_update = false;
            m.update = UpdateState::Checking;
            (install, m.settings.auto_update, m.pending.take())
        };
        let available = match pending.filter(|_| install) {
            Some(available) => Some(available),
            None => match updater::check() {
                Ok(available) => available,
                Err(e) => {
                    let mut m = self.model();
                    m.update = UpdateState::Failed(format!("檢查更新失敗：{e:#}"));
                    m.next_update_check = Instant::now() + UPDATE_RETRY;
                    m.busy = false;
                    m.revision += 1;
                    return;
                }
            },
        };
        let Some(available) = available else {
            let mut m = self.model();
            m.update = UpdateState::UpToDate;
            m.next_update_check = Instant::now() + UPDATE_INTERVAL;
            m.busy = false;
            m.revision += 1;
            return;
        };
        let version = available.version.clone();
        if !(install || auto) {
            let mut m = self.model();
            m.update = UpdateState::Available(version);
            m.pending = Some(available);
            m.next_update_check = Instant::now() + UPDATE_INTERVAL;
            m.busy = false;
            m.revision += 1;
            return;
        }
        {
            let mut m = self.model();
            m.update = UpdateState::Installing(version.clone());
            m.revision += 1;
        }
        self.line(&format!("開始更新到 v{version}"));
        let result = updater::install(&available, &mut |s| self.line(s))
            .and_then(|exe| updater::relaunch(&exe));
        let mut m = self.model();
        match result {
            Ok(()) => {
                drop(m);
                self.line(&format!("已安裝 v{version}，重新啟動"));
                m = self.model();
                m.exit = true;
                m.stop = true;
            }
            Err(e) => {
                let message = format!("更新失敗：{e:#}");
                drop(m);
                self.line(&message);
                m = self.model();
                m.update = UpdateState::Failed(message);
                m.pending = Some(available);
                m.next_update_check = Instant::now() + UPDATE_RETRY;
            }
        }
        m.busy = false;
        m.revision += 1;
    }
    /// 在背景開啟專用瀏覽器等待使用者手動綁定；成功後立即執行一次每日流程。
    fn bind(&self) {
        self.line("開始綁定：開啟專用瀏覽器");
        let result = binding::bind(&self.store, &self.paths.profile, &mut |s| self.line(s));
        let message = match &result {
            Ok(()) => "綁定完成".to_owned(),
            Err(e) => format!("綁定失敗：{e:#}"),
        };
        self.line(&message);
        let account = account(&self.store);
        let mut m = self.model();
        m.account = account;
        m.busy = false;
        if result.is_ok() {
            m.notice.clear();
            // 重新綁定後今天可以再跑，不受先前「需要重新綁定」的停止重試影響。
            m.history.binding_day = None;
            if let Err(e) = storage::save(&self.paths.state, &m.history) {
                m.notice = format!("儲存狀態失敗：{e:#}");
            }
            m.manual = true;
        } else {
            m.notice = message;
        }
        m.revision += 1;
    }
    fn execute(&self, client: &Client) {
        self.line("開始每日執行");
        let run = daily::run_once(client, &self.store, &mut |s| self.line(s));
        let (kind, message) = match run.outcome {
            Outcome::Done => (ResultKind::Done, "今日已完成".into()),
            Outcome::Failed(e) => (ResultKind::Failed, format!("失敗：{e}")),
            Outcome::NeedsBinding(e) => (ResultKind::NeedsBinding, format!("需要重新綁定：{e}")),
        };
        self.line(&message);
        let account = account(&self.store);
        let mut m = self.model();
        let day = run.started_at.date_naive();
        match kind {
            ResultKind::Done => m.history.success_day = Some(day),
            ResultKind::NeedsBinding => m.history.binding_day = Some(day),
            ResultKind::Failed => {}
        }
        if let Some(report) = &run.report {
            m.history.today = summary::from_report(report);
        }
        m.history.last = Some(Attempt {
            started: run.started_at,
            ended: client.now(),
            kind,
            message,
        });
        if let Err(e) = storage::save(&self.paths.state, &m.history) {
            m.blocked = true;
            m.notice = format!("儲存狀態失敗，排程已停止：{e:#}");
        }
        m.account = account;
        m.busy = false;
        m.revision += 1;
    }
}

impl Model {
    pub fn next_label(&self) -> String {
        if self.blocked {
            return "狀態檔錯誤，排程已停止".into();
        }
        if self.busy || self.manual {
            return "執行中".into();
        }
        schedule::next(SystemClock.now(), &self.settings, &self.history, false)
            .map(|t| t.format("%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "已暫停".into())
    }
    pub fn result(&self) -> String {
        self.history
            .last
            .as_ref()
            .map(|a| format!("{}　{}", a.started.format("%m-%d %H:%M"), a.message))
            .unwrap_or_else(|| "尚無執行紀錄".into())
    }
    /// 首頁與側邊欄顯示的整體狀態。
    pub fn status(&self) -> (&'static str, Tone) {
        if self.blocked {
            return ("狀態檔錯誤", Tone::Warn);
        }
        if self.busy || self.manual || self.bind {
            return ("執行中", Tone::Neutral);
        }
        let today = SystemClock.now().with_timezone(&taipei()).date_naive();
        match &self.history.last {
            _ if self.account.sites.iter().all(|(_, saved)| !saved) => ("尚未綁定", Tone::Warn),
            Some(last) if last.started.with_timezone(&taipei()).date_naive() == today => {
                match last.kind {
                    ResultKind::Done => ("今日已完成", Tone::Good),
                    ResultKind::NeedsBinding => ("需要重新綁定", Tone::Warn),
                    ResultKind::Failed => ("執行失敗，稍後重試", Tone::Warn),
                }
            }
            _ if self.settings.paused => ("排程已暫停", Tone::Neutral),
            _ => ("等待今日執行", Tone::Neutral),
        }
    }
    /// 今日摘要是否屬於今天。
    pub fn summary_is_today(&self) -> bool {
        let today = SystemClock.now().with_timezone(&taipei()).date_naive();
        self.history.success_day == Some(today)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    use nsh_benefits_core::{HttpError, Request, Response, Transport};
    #[derive(Debug)]
    struct Offline;
    impl Transport for Offline {
        fn send(&self, _: &Request) -> std::result::Result<Response, HttpError> {
            panic!("空白帳號不得發出網路請求")
        }
    }
    fn isolated(path: &Path) -> Arc<Runtime> {
        Runtime::with_store(
            Paths {
                config: path.join("settings.json"),
                state: path.join("state.json"),
                log: path.join("daily.log"),
                lock: path.join("app.lock"),
                profile: path.join("browser-profile"),
            },
            path.join("sessions.json"),
        )
        .expect("載入隔離資料")
    }
    #[test]
    fn unbound_run_survives_restart_and_suppresses_retries() {
        let dir = tempfile::tempdir().expect("測試目錄");
        let runtime = isolated(dir.path());
        let client = Client::new(Arc::new(Offline), Arc::new(SystemClock));
        runtime.execute(&client);
        let history: History = storage::read(&runtime.paths.state).expect("狀態應可重新載入");
        let last = history.last.as_ref().expect("應有執行紀錄");
        assert!(last.kind == ResultKind::NeedsBinding);
        assert_eq!(history.binding_day, Some(last.started.date_naive()));
        assert!(
            storage::tail(&runtime.paths.log, LOG_LINES)
                .expect("執行紀錄")
                .last()
                .is_some_and(|s| s.contains("需要重新綁定"))
        );
        assert_eq!(runtime.model().status().0, "尚未綁定");
    }
    #[test]
    fn time_steps_wrap_and_theme_choices_persist() {
        let dir = tempfile::tempdir().expect("測試目錄");
        let runtime = isolated(dir.path());
        runtime.act(Action::HourDown);
        runtime.act(Action::MinuteDown);
        runtime.act(Action::MinuteDown);
        runtime.act(Action::Theme(ThemeMode::Dark));
        runtime.act(Action::Accent(Accent::Crimson));
        let saved: Settings = storage::read(&runtime.paths.config).expect("設定應已保存");
        assert_eq!(saved.time.format("%H:%M").to_string(), "23:00");
        assert_eq!(
            (saved.theme, saved.accent),
            (ThemeMode::Dark, Accent::Crimson)
        );
        assert_eq!(runtime.model().settings.time.hour(), 23);
    }
}
