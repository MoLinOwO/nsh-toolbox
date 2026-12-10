//! 視窗與匣選單共用同一個背景工作者：綁定、各任務的每日流程與自動更新依序執行，不會同時進行。
use crate::{
    binding, codes,
    schedule::{self, Attempt, History, Job, ResultKind, Settings, Task},
    storage::{self, Paths},
    summary::{self, Summary, Tone},
    theme::{Accent, ThemeMode},
    updater,
};
use anyhow::Result;
use chrono::{DateTime, FixedOffset, TimeDelta};
use nsh_benefits_core::{
    Client, Clock, Error, Site, Store, SystemClock, WindowState,
    benefits::Selection,
    daily::{self, Outcome},
    default_store_path,
    discord::{self, CheckIn},
    expires_at,
    lottery::MAX_TICKETS,
    taipei,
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
/// 啟動後先讀一次兌換碼，讓總覽卡片顯示目前狀態。
const CODE_FIRST_CHECK: TimeDelta = TimeDelta::seconds(20);

#[derive(Clone, Copy)]
pub(crate) enum Action {
    /// 立即執行所有啟用的任務。
    Run,
    /// 立即執行單一任務。
    RunJob(Job),
    Bind,
    /// 開啟專用瀏覽器讓使用者登入 Discord。
    DiscordLogin,
    Pause,
    Autostart,
    AutoUpdate,
    /// 切換霧化玻璃背景。
    Glass,
    /// 切換單一任務的排程開關。
    Toggle(Job),
    HourUp(Job),
    HourDown(Job),
    MinuteUp(Job),
    MinuteDown(Job),
    /// 每日抽獎投入張數 +1／−1（1～5，不循環）。
    TicketsUp,
    TicketsDown,
    Theme(ThemeMode),
    Accent(Accent),
    UpdateThemes,
    CheckUpdate,
    InstallUpdate,
    /// 立刻重新讀取粉專兌換碼。
    RefreshCode,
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
    pub uid: Option<String>,
    /// 伺服器名稱；舊登入資料尚未補上名稱時顯示伺服器 ID。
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
    /// 等待手動執行的任務。
    queued: Vec<Job>,
    bind: bool,
    discord_login: bool,
    stop: bool,
    blocked: bool,
    update_themes: bool,
    check_update: bool,
    install_update: bool,
    next_update_check: Instant,
    /// 下次讀取兌換碼 RSS 的時間；用牆上時間，睡眠喚醒後也不會錯過。
    next_code_check: DateTime<FixedOffset>,
    pending: Option<updater::Available>,
}

pub(crate) struct Runtime {
    pub paths: Paths,
    store: PathBuf,
    model: Mutex<Model>,
    wake: Condvar,
}

pub(crate) fn short_name(site: Site) -> &'static str {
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
                uid: None,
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
        uid: role.and_then(|s| s.role_id.clone()),
        server: role.and_then(|s| s.server_name.clone().or_else(|| s.server_id.clone())),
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
            queued: Vec::new(),
            bind: false,
            discord_login: false,
            stop: false,
            blocked: false,
            revision: 0,
            update: UpdateState::Idle,
            exit: false,
            update_themes: false,
            check_update: false,
            install_update: false,
            next_update_check: Instant::now() + UPDATE_FIRST_CHECK,
            next_code_check: SystemClock.now() + CODE_FIRST_CHECK,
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
            Action::Run | Action::RunJob(_) | Action::Bind | Action::DiscordLogin if m.blocked => {
                Err(anyhow::anyhow!("請先修復狀態檔，再重新啟動"))
            }
            Action::Run | Action::RunJob(_) if m.busy => Ok(()),
            Action::Run => {
                m.queue_enabled(|_| true);
                if m.queued.is_empty() {
                    Err(anyhow::anyhow!("沒有啟用的任務，請到設定頁開啟"))
                } else {
                    Ok(())
                }
            }
            Action::RunJob(job) => {
                if !m.queued.contains(&job) {
                    m.queued.push(job);
                }
                Ok(())
            }
            Action::Bind if m.busy || m.bind => Ok(()),
            Action::Bind => {
                m.bind = true;
                Ok(())
            }
            Action::DiscordLogin if m.busy || m.discord_login => Ok(()),
            Action::DiscordLogin => {
                m.discord_login = true;
                Ok(())
            }
            Action::UpdateThemes => {
                m.update_themes = true;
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
            Action::RefreshCode => {
                m.next_code_check = SystemClock.now();
                Ok(())
            }
            _ => self.change(&mut m, action),
        };
        m.notice = result.err().map(|e| format!("{e:#}")).unwrap_or_default();
        m.revision += 1;
        self.wake.notify_one();
    }
    fn change(&self, m: &mut Model, action: Action) -> Result<()> {
        let mut s = m.settings.clone();
        let shift = |s: &mut Settings, job: Job, minutes: i64| {
            let task = s.task_mut(job);
            task.time = task
                .time
                .overflowing_add_signed(TimeDelta::minutes(minutes))
                .0;
        };
        match action {
            Action::Pause => s.paused = !s.paused,
            Action::AutoUpdate => s.auto_update = !s.auto_update,
            Action::Glass => s.glass = !s.glass,
            Action::Autostart => {
                s.autostart = !s.autostart;
                storage::autostart(s.autostart)?;
            }
            Action::Toggle(job) => {
                let task = s.task_mut(job);
                task.enabled = !task.enabled;
            }
            Action::HourUp(job) => shift(&mut s, job, 60),
            Action::HourDown(job) => shift(&mut s, job, -60),
            Action::MinuteUp(job) => shift(&mut s, job, 5),
            Action::MinuteDown(job) => shift(&mut s, job, -5),
            Action::TicketsUp => s.tickets = (s.tickets + 1).min(MAX_TICKETS),
            Action::TicketsDown => s.tickets = s.tickets.saturating_sub(1).max(1),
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
            if m.discord_login {
                m.busy = true;
                m.discord_login = false;
                m.revision += 1;
                drop(m);
                self.discord_login();
                m = self.model();
                continue;
            }
            let mut jobs = std::mem::take(&mut m.queued);
            if !m.blocked {
                for job in m.due(now, catch_up) {
                    if !jobs.contains(&job) {
                        jobs.push(job);
                    }
                }
            } else {
                jobs.clear();
            }
            if !jobs.is_empty() {
                m.busy = true;
                m.revision += 1;
                drop(m);
                let client = Client::live();
                for job in jobs {
                    self.execute(&client, job);
                }
                m = self.model();
                m.busy = false;
                m.revision += 1;
                continue;
            }
            if std::mem::take(&mut m.update_themes) {
                m.busy = true;
                m.revision += 1;
                drop(m);
                let result =
                    crate::theme_pack::download(&self.paths.config.with_file_name("schools.json"));
                m = self.model();
                m.busy = false;
                m.notice = result
                    .map(str::to_owned)
                    .unwrap_or_else(|e| format!("主題包更新失敗：{e:#}"));
                m.revision += 1;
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
            if now >= m.next_code_check {
                // 讀 RSS 很快，不標示忙碌，也不擋住手動操作。
                m.next_code_check = now + TimeDelta::minutes(codes::POLL_MINUTES);
                drop(m);
                self.refresh_code();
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
    /// 讀取粉專 RSS 的兌換碼；換新碼時寫入紀錄並保存，再依結果排定下次讀取。
    fn refresh_code(&self) {
        let result = codes::fetch();
        let mut m = self.model();
        let message = match result {
            Ok(Some(code)) if m.history.code.as_ref() != Some(&code) => {
                let message = format!("粉專兌換碼：{}，可用到 {}", code.code, code.last_minute());
                m.history.code = Some(code);
                if let Err(e) = storage::save(&self.paths.state, &m.history) {
                    m.notice = format!("儲存狀態失敗：{e:#}");
                }
                Some(message)
            }
            Ok(_) => None,
            Err(e) => Some(format!("讀取兌換碼失敗：{e:#}")),
        };
        m.next_code_check = codes::next_check(SystemClock.now(), m.history.code.as_ref());
        m.revision += 1;
        drop(m);
        if let Some(message) = message {
            self.line(&message);
        }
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
            for (job, task) in &mut m.history.tasks {
                if job.site().is_some() {
                    task.binding_day = None;
                }
            }
            if let Err(e) = storage::save(&self.paths.state, &m.history) {
                m.notice = format!("儲存狀態失敗：{e:#}");
            }
            m.queue_enabled(|job| job.site().is_some());
        } else {
            m.notice = message;
        }
        m.revision += 1;
    }
    /// 在背景開啟專用瀏覽器等待使用者登入 Discord；成功後若已啟用則立即簽到一次。
    fn discord_login(&self) {
        self.line("Discord：開啟專用瀏覽器，請登入");
        let result = discord::login_with_new_browser(
            &self.paths.profile,
            Duration::from_secs(600),
            &mut |s| self.line(s),
        );
        let message = match &result {
            Ok(()) => "Discord：登入完成".to_owned(),
            Err(e) => format!("Discord：登入失敗：{e}"),
        };
        self.line(&message);
        let mut m = self.model();
        m.busy = false;
        if result.is_ok() {
            m.notice.clear();
            if let Some(task) = m.history.tasks.get_mut(&Job::Discord) {
                task.binding_day = None;
            }
            if let Err(e) = storage::save(&self.paths.state, &m.history) {
                m.notice = format!("儲存狀態失敗：{e:#}");
            }
            m.queue_enabled(|job| job == Job::Discord);
        } else {
            m.notice = message;
        }
        m.revision += 1;
    }
    /// 執行一次 Discord 簽到，換成與官網活動相同的結果格式。
    fn discord(&self) -> (ResultKind, String, Option<Vec<Summary>>) {
        let done = |detail: &str| {
            let row = Summary {
                title: Job::Discord.name().to_owned(),
                detail: detail.to_owned(),
                tone: Tone::Good,
            };
            (ResultKind::Done, detail.to_owned(), Some(vec![row]))
        };
        match discord::check_in_with_new_browser(&self.paths.profile, &mut |s| self.line(s)) {
            Ok(CheckIn::Success) => done("簽到成功"),
            Ok(CheckIn::AlreadyDone) => done("今日已簽到"),
            Err(Error::NeedsBinding(e)) => (ResultKind::NeedsBinding, e, None),
            Err(e) => (ResultKind::Failed, format!("失敗：{e}"), None),
        }
    }
    fn execute(&self, client: &Client, job: Job) {
        let name = job.name();
        self.line(&format!("{name}：開始執行"));
        let started = client.now();
        let (kind, message, rows) = match job.site() {
            Some(site) => {
                let tickets = self.model().settings.tickets;
                let run = daily::run_once(
                    client,
                    &self.store,
                    Selection::Only(site),
                    tickets,
                    &mut |s| self.line(s),
                );
                let rows = run.report.as_ref().map(summary::from_report);
                match run.outcome {
                    Outcome::Done => (ResultKind::Done, "今日已完成".into(), rows),
                    Outcome::Failed(e) => (ResultKind::Failed, format!("失敗：{e}"), rows),
                    Outcome::NeedsBinding(e) => {
                        (ResultKind::NeedsBinding, format!("需要重新綁定：{e}"), rows)
                    }
                }
            }
            None => self.discord(),
        };
        self.line(&format!("{name}：{message}"));
        let account = account(&self.store);
        let mut m = self.model();
        let day = started.with_timezone(&taipei()).date_naive();
        let task = m.history.tasks.entry(job).or_default();
        match kind {
            ResultKind::Done => task.success_day = Some(day),
            ResultKind::NeedsBinding => task.binding_day = Some(day),
            ResultKind::Failed => {}
        }
        if let Some(rows) = rows {
            task.summary = rows;
        }
        task.last = Some(Attempt {
            started,
            ended: client.now(),
            kind,
            message,
        });
        if let Err(e) = storage::save(&self.paths.state, &m.history) {
            m.blocked = true;
            m.notice = format!("儲存狀態失敗，排程已停止：{e:#}");
        }
        m.account = account;
        m.revision += 1;
    }
}

impl Model {
    /// 顯示用的任務順序：可執行的依時間由早到晚，停用或活動已結束的排最後。
    pub fn ordered_tasks(&self) -> Vec<&Task> {
        let now = SystemClock.now();
        let mut tasks: Vec<_> = self.settings.tasks.iter().collect();
        tasks.sort_by_key(|task| {
            let idle = !task.enabled || task.job.window_state(now) != WindowState::Active;
            (idle, task.time, task.job)
        });
        tasks
    }
    /// 設定頁的任務順序：固定依任務種類，不隨時間或開關改變。
    pub fn settings_tasks(&self) -> Vec<&Task> {
        let mut tasks: Vec<_> = self.settings.tasks.iter().collect();
        tasks.sort_by_key(|task| task.job);
        tasks
    }
    /// 把符合條件、已啟用且開放中的任務排入手動執行。
    fn queue_enabled(&mut self, wanted: impl Fn(Job) -> bool) {
        let now = SystemClock.now();
        for task in &self.settings.tasks {
            if task.enabled
                && wanted(task.job)
                && task.job.window_state(now) == WindowState::Active
                && !self.queued.contains(&task.job)
            {
                self.queued.push(task.job);
            }
        }
    }
    /// 排程時間已到的任務。
    fn due(&self, now: DateTime<FixedOffset>, catch_up: bool) -> Vec<Job> {
        self.settings
            .tasks
            .iter()
            .filter(|task| self.next(task, now, catch_up).is_some_and(|t| t <= now))
            .map(|task| task.job)
            .collect()
    }
    fn next(
        &self,
        task: &Task,
        now: DateTime<FixedOffset>,
        catch_up: bool,
    ) -> Option<DateTime<FixedOffset>> {
        if task.job.window_state(now) != WindowState::Active {
            return None;
        }
        let history = self.history.task(task.job);
        schedule::next(now, task, self.settings.paused, history, catch_up)
    }
    fn running(&self) -> bool {
        self.busy || self.bind || self.discord_login || !self.queued.is_empty()
    }
    /// 所有任務中最早的下次執行時間。
    pub fn next_label(&self) -> String {
        if self.blocked {
            return "狀態檔錯誤，排程已停止".into();
        }
        if self.running() {
            return "執行中".into();
        }
        let now = SystemClock.now();
        self.settings
            .tasks
            .iter()
            .filter_map(|task| self.next(task, now, false))
            .min()
            .map(|t| t.format("%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "已暫停".into())
    }
    /// 最近一次執行的時間與結果。
    pub fn result(&self) -> String {
        self.history
            .tasks
            .iter()
            .filter_map(|(job, task)| task.last.as_ref().map(|a| (*job, a)))
            .max_by_key(|(_, a)| a.started)
            .map(|(job, a)| {
                format!(
                    "{}　{}：{}",
                    a.started.format("%m-%d %H:%M"),
                    job.name(),
                    a.message
                )
            })
            .unwrap_or_else(|| "尚無執行紀錄".into())
    }
    fn today() -> chrono::NaiveDate {
        SystemClock.now().with_timezone(&taipei()).date_naive()
    }
    /// 單一任務今天的狀態。
    pub fn task_state(&self, task: &Task) -> (String, Tone) {
        let now = SystemClock.now();
        match task.job.window_state(now) {
            WindowState::NotStarted => return ("尚未開始".into(), Tone::Neutral),
            WindowState::Expired => return ("活動已結束".into(), Tone::Neutral),
            WindowState::Active => {}
        }
        let today = Self::today();
        let history = self.history.task(task.job);
        let failed_today = history.last.as_ref().is_some_and(|last| {
            last.kind == ResultKind::Failed
                && last.started.with_timezone(&taipei()).date_naive() == today
        });
        if self.queued.contains(&task.job) {
            ("等待執行".into(), Tone::Neutral)
        } else if history.success_day == Some(today) {
            ("今日已完成".into(), Tone::Good)
        } else if history.binding_day == Some(today) && task.job == Job::Discord {
            ("需要登入 Discord".into(), Tone::Warn)
        } else if history.binding_day == Some(today) {
            ("需要重新綁定".into(), Tone::Warn)
        } else if failed_today {
            ("失敗，稍後重試".into(), Tone::Warn)
        } else if !task.enabled {
            ("已停用".into(), Tone::Neutral)
        } else if self.settings.paused {
            ("排程已暫停".into(), Tone::Neutral)
        } else {
            (format!("等待 {}", task.time.format("%H:%M")), Tone::Neutral)
        }
    }
    /// 單一任務今天完成時的結果摘要；今天還沒完成時為空。
    pub fn task_summary(&self, job: Job) -> &[Summary] {
        let history = self.history.task(job);
        if history.success_day == Some(Self::today()) {
            &history.summary
        } else {
            &[]
        }
    }
    /// 首頁與側邊欄顯示的整體狀態。
    pub fn status(&self) -> (String, Tone) {
        if self.blocked {
            return ("狀態檔錯誤".into(), Tone::Warn);
        }
        if self.running() {
            return ("執行中".into(), Tone::Neutral);
        }
        if self.account.sites.iter().all(|(_, saved)| !saved) {
            return ("尚未綁定".into(), Tone::Warn);
        }
        let now = SystemClock.now();
        let states: Vec<_> = self
            .settings
            .tasks
            .iter()
            .filter(|t| t.enabled && t.job.window_state(now) == WindowState::Active)
            .map(|t| self.task_state(t))
            .collect();
        let done = states
            .iter()
            .filter(|(_, tone)| *tone == Tone::Good)
            .count();
        if let Some((label, _)) = states.iter().find(|(_, tone)| *tone == Tone::Warn) {
            return (label.clone(), Tone::Warn);
        }
        if states.is_empty() {
            ("沒有啟用的任務".into(), Tone::Neutral)
        } else if done == states.len() {
            ("今日已完成".into(), Tone::Good)
        } else if self.settings.paused {
            ("排程已暫停".into(), Tone::Neutral)
        } else if done > 0 {
            (format!("今日完成 {done}/{}", states.len()), Tone::Neutral)
        } else {
            ("等待今日執行".into(), Tone::Neutral)
        }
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
        runtime.execute(&client, Job::Vip);
        let history: History = storage::read(&runtime.paths.state).expect("狀態應可重新載入");
        let task = history.task(Job::Vip);
        let last = task.last.as_ref().expect("應有執行紀錄");
        assert!(last.kind == ResultKind::NeedsBinding);
        assert_eq!(task.binding_day, Some(last.started.date_naive()));
        assert!(
            history.task(Job::Official).last.is_none(),
            "其他活動不受影響"
        );
        assert!(
            storage::tail(&runtime.paths.log, LOG_LINES)
                .expect("執行紀錄")
                .last()
                .is_some_and(|s| s.contains("需要重新綁定"))
        );
        assert_eq!(runtime.model().status().0, "尚未綁定");
    }
    #[test]
    fn each_site_keeps_its_own_time_and_switch() {
        let dir = tempfile::tempdir().expect("測試目錄");
        let runtime = isolated(dir.path());
        runtime.act(Action::HourDown(Job::Vip));
        runtime.act(Action::MinuteDown(Job::Vip));
        runtime.act(Action::MinuteDown(Job::Vip));
        runtime.act(Action::MinuteUp(Job::Official));
        runtime.act(Action::Toggle(Job::Anniversary2026));
        runtime.act(Action::Toggle(Job::Discord));
        runtime.act(Action::Theme(ThemeMode::Dark));
        let xuehe = Accent::try_from("xuehe".to_owned()).expect("內建流派");
        runtime.act(Action::Accent(xuehe));
        let saved: Settings = storage::read(&runtime.paths.config).expect("設定應已保存");
        let times: Vec<_> = saved
            .tasks
            .iter()
            .map(|t| (t.time.format("%H:%M").to_string(), t.enabled))
            .collect();
        assert_eq!(
            times,
            [
                ("23:00".to_owned(), true),
                ("00:15".to_owned(), true),
                ("00:10".to_owned(), false),
                ("00:10".to_owned(), true)
            ]
        );
        assert_eq!((saved.theme, saved.accent), (ThemeMode::Dark, xuehe));
        assert_eq!(runtime.model().settings.tasks[0].time.hour(), 23);
    }
    #[test]
    fn tasks_show_by_time_with_disabled_last() {
        let dir = tempfile::tempdir().expect("測試目錄");
        let runtime = isolated(dir.path());
        runtime.act(Action::HourUp(Job::Vip));
        runtime.act(Action::MinuteDown(Job::Official));
        let m = runtime.model();
        // 二週年活動結束後會排到最後，只比較其他任務的相對順序。
        let order: Vec<_> = m
            .ordered_tasks()
            .iter()
            .map(|t| t.job)
            .filter(|&job| job != Job::Anniversary2026)
            .collect();
        assert_eq!(order, [Job::Official, Job::Vip, Job::Discord]);
        // 設定頁不隨時間與開關移位，連點同一個按鈕都作用在同一個任務。
        drop(m);
        runtime.act(Action::Toggle(Job::Official));
        let m = runtime.model();
        let fixed: Vec<_> = m.settings_tasks().iter().map(|t| t.job).collect();
        assert_eq!(
            fixed,
            [Job::Vip, Job::Official, Job::Anniversary2026, Job::Discord]
        );
    }
}
