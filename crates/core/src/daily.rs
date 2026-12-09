//! 背景排程每天呼叫一次的完整流程：重新簽發失效的登入，再簽到、領獎與投入抽獎。

use std::path::Path;

use chrono::{DateTime, FixedOffset};

use crate::api::Client;
use crate::benefits::{self, Mode, RunReport, Selection};
use crate::error::Error;
use crate::store::Store;

/// 每日流程的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// 全部完成（含原本已完成或未達條件而跳過的項目）。
    Done,
    /// 登入憑證失效，需要使用者重新綁定；當天不應自動重試。
    NeedsBinding(String),
    /// 其他失敗；網路問題可稍後重試，重試前工具會先重新查詢狀態。
    Failed(String),
}

/// 一次每日流程的紀錄。
#[derive(Debug, Clone)]
pub struct DailyRun {
    /// 開始時間（台北）。
    pub started_at: DateTime<FixedOffset>,
    /// 結果。
    pub outcome: Outcome,
    /// 輸出紀錄。
    pub log: Vec<String>,
    /// 領獎與抽獎的結構化結果；流程在領獎前停止時為 `None`。
    pub report: Option<RunReport>,
}

/// 對 `selection` 的站點執行一次每日流程。
///
/// 選到且已保存的 session 先以唯讀路徑檢查；失效時用仍有效的 roleInfoToken 重新簽發並存檔。
/// 接著執行 [`benefits::run_with_tickets`]（[`Mode::Claim`]），每日抽獎投入 `tickets` 張。
pub fn run_once(
    client: &Client,
    store_path: &Path,
    selection: Selection,
    tickets: u64,
    out: &mut dyn FnMut(&str),
) -> DailyRun {
    let started_at = client.now();
    let mut log = Vec::new();
    let (outcome, report) = {
        let mut emit = |line: &str| {
            log.push(line.to_owned());
            out(line);
        };
        match refresh_and_claim(client, store_path, selection, tickets, &mut emit) {
            Ok(report) => (Outcome::Done, Some(report)),
            Err(Error::NeedsBinding(message)) => (Outcome::NeedsBinding(message), None),
            Err(error) => (Outcome::Failed(error.to_string()), None),
        }
    };
    DailyRun {
        started_at,
        outcome,
        log,
        report,
    }
}

fn refresh_and_claim(
    client: &Client,
    store_path: &Path,
    selection: Selection,
    tickets: u64,
    out: &mut dyn FnMut(&str),
) -> crate::Result<RunReport> {
    let mut store = Store::load(store_path)?;
    if store.is_empty() {
        return Err(Error::NeedsBinding("尚未綁定帳號，請先完成綁定".to_owned()));
    }
    let now = client.now();
    let sites: Vec<_> = store
        .iter()
        .map(|(site, _)| site)
        .filter(|site| selection == Selection::All || selection == Selection::Only(*site))
        .collect();
    let mut changed = false;
    for site in sites {
        if site.require_active(now).is_err() {
            continue;
        }
        let Some(session) = store.get(site) else {
            continue;
        };
        if client.probe(site, session)?.is_ok() {
            if session.server_name.is_none()
                && let Some(name) = client.server_name(site, session)
            {
                let mut session = session.clone();
                session.server_name = Some(name);
                store.insert(site, session);
                changed = true;
            }
            continue;
        }
        out(&format!("{}：登入已失效，重新簽發", site.label()));
        let (token, cookie) = match store.role_source(Some(site), now) {
            Some((_, source)) if source.has_live_role_token(now) => (
                source.role_info_token.clone().unwrap_or_default(),
                source.role_cookie.clone(),
            ),
            _ => return Err(Error::NeedsBinding("角色憑證已過期，請重新綁定".to_owned())),
        };
        let fresh = client
            .build_session(site, &token, cookie.as_deref())
            .map_err(|error| match error {
                Error::Stop(message) => Error::NeedsBinding(message),
                other => other,
            })?;
        store.insert(site, fresh);
        changed = true;
    }
    if changed {
        store.save(store_path)?;
    }
    benefits::run_with_tickets(client, &store, selection, Mode::Claim, tickets, out)
}
