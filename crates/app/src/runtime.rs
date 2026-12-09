//! 視窗與匣選單共用同一個背景工作者。
use crate::{
    binding,
    schedule::{self, Attempt, History, ResultKind, Settings},
    storage::{self, Paths},
};
use anyhow::Result;
use chrono::{TimeDelta, Timelike};
use nsh_benefits_core::{
    Client, Clock, Site, Store, SystemClock,
    daily::{self, Outcome},
    default_store_path,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::Duration,
};

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Run,
    Bind,
    Pause,
    Autostart,
    Hour,
    Minute,
}
pub(crate) struct Model {
    pub settings: Settings,
    pub history: History,
    pub lines: Vec<String>,
    pub account: Vec<String>,
    pub notice: String,
    pub busy: bool,
    pub revision: u64,
    manual: bool,
    bind: bool,
    stop: bool,
    blocked: bool,
}
pub(crate) struct Runtime {
    pub paths: Paths,
    store: PathBuf,
    model: Mutex<Model>,
    wake: Condvar,
}
fn account(path: &Path) -> Vec<String> {
    let Ok(store) = Store::load(path) else {
        return vec!["無法讀取帳號資料，請檢查 session 檔格式與權限".into()];
    };
    let role = store
        .role_source(None, SystemClock.now())
        .map(|(_, s)| s)
        .or_else(|| store.iter().next().map(|(_, s)| s));
    let mut rows = vec![];
    if let Some(s) = role {
        rows.push(format!(
            "{}　／　伺服器 {}",
            s.role_name.as_deref().unwrap_or("未知角色"),
            s.server_id.as_deref().unwrap_or("未知")
        ));
        let expiry = s
            .role_info_token
            .as_deref()
            .and_then(nsh_benefits_core::expires_at)
            .or(s.role_info_exp)
            .and_then(chrono::DateTime::from_timestamp_secs)
            .map(|d| {
                d.with_timezone(&nsh_benefits_core::taipei())
                    .format("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "未知".into());
        rows.push(format!(
            "角色憑證 {}　到期日 {}",
            if s.role_info_token.is_some() {
                "••••••"
            } else {
                "未保存"
            },
            expiry
        ));
    } else {
        rows.push("尚未綁定帳號".into())
    }
    for site in Site::ALL {
        rows.push(format!(
            "{}　{}",
            site.label(),
            if store.get(site).is_some_and(|s| !s.account_token.is_empty()) {
                "已保存　••••••"
            } else {
                "未保存"
            }
        ));
    }
    rows
}
impl Runtime {
    pub fn load(paths: Paths) -> Result<Arc<Self>> {
        Self::with_store(paths, default_store_path())
    }
    fn with_store(paths: Paths, store: PathBuf) -> Result<Arc<Self>> {
        let settings = storage::read(&paths.config)?;
        let history = storage::read(&paths.state)?;
        let lines = storage::tail(&paths.log)?;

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
            Action::Run if m.blocked => Err(anyhow::anyhow!("請先修復狀態檔，再重新啟動")),
            Action::Run if m.busy || m.manual => Ok(()),
            Action::Run => {
                m.manual = true;
                Ok(())
            }
            Action::Bind if m.blocked => Err(anyhow::anyhow!("請先修復狀態檔，再重新啟動")),
            Action::Bind if m.busy || m.bind => Ok(()),
            Action::Bind => {
                m.bind = true;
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
        match action {
            Action::Pause => s.paused = !s.paused,
            Action::Autostart => {
                s.autostart = !s.autostart;
                storage::autostart(s.autostart)?;
            }
            Action::Hour => {
                s.time = s
                    .time
                    .with_hour((s.time.hour() + 1) % 24)
                    .expect("小時已取餘數")
            }
            Action::Minute => {
                s.time = s
                    .time
                    .with_minute((s.time.minute() + 1) % 60)
                    .expect("分鐘已取餘數")
            }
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
        if m.lines.len() >= 8 {
            m.lines.remove(0);
        }
        m.lines.push(line);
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_benefits_core::{HttpError, Request, Response, Transport};
    #[derive(Debug)]
    struct Offline;
    impl Transport for Offline {
        fn send(&self, _: &Request) -> std::result::Result<Response, HttpError> {
            panic!("空白帳號不得發出網路請求")
        }
    }
    #[test]
    fn unbound_run_survives_restart_and_suppresses_retries() {
        let dir = tempfile::tempdir().expect("測試目錄");
        let path = dir.path();
        let runtime = Runtime::with_store(
            Paths {
                config: path.join("settings.json"),
                state: path.join("state.json"),
                log: path.join("daily.log"),
                lock: path.join("app.lock"),
                profile: path.join("browser-profile"),
            },
            path.join("sessions.json"),
        )
        .expect("載入隔離資料");
        let client = Client::new(Arc::new(Offline), Arc::new(SystemClock));
        runtime.execute(&client);
        let history: History = storage::read(&runtime.paths.state).expect("狀態應可重新載入");
        let last = history.last.as_ref().expect("應有執行紀錄");
        assert!(last.kind == ResultKind::NeedsBinding);
        assert_eq!(history.binding_day, Some(last.started.date_naive()));
        assert!(
            storage::tail(&runtime.paths.log)
                .expect("執行紀錄")
                .last()
                .is_some_and(|s| s.contains("需要重新綁定"))
        );
    }
}
