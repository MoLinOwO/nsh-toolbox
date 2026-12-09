//! 透過本機瀏覽器遠端偵錯（CDP）擷取、恢復及清除活動登入。

use std::collections::VecDeque;
use std::env;
use std::fmt;
use std::fs;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::{HeaderValue, Uri};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;

use crate::clock::{Clock, SystemClock};
use tungstenite::{Message, WebSocket};
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

use crate::api::{ACCOUNT_COOKIE, MINT_PATH, ROLE_COOKIE};
use crate::error::{Error, Result};
use crate::site::{API, Site};
use crate::token;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(250);
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const COOKIE_DOMAIN: &str = ".swordofjustice.com";

/// 本機瀏覽器遠端偵錯位址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// HTTP(S) 來源，例如 http://127.0.0.1:9222。
    Url(String),
    /// 包含 DevToolsActivePort 的專用資料目錄。
    ProfileDir(PathBuf),
}

/// 已以手動登入流程取得的角色憑證。
#[derive(Clone, PartialEq, Eq)]
pub struct Captured {
    /// 網站核發的角色憑證。
    pub role_info_token: String,
    /// 用於簽發活動登入的角色 cookie。
    pub role_cookie: Option<String>,
}

impl fmt::Debug for Captured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Captured")
            .field("has_role_cookie", &self.role_cookie.is_some())
            .finish_non_exhaustive()
    }
}

/// Chromium 瀏覽器種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserKind {
    /// Microsoft Edge。
    Edge,
    /// Google Chrome 或系統上的 Chromium。
    Chrome,
}

/// 已啟動的瀏覽器程序及其遠端偵錯位址。
#[derive(Debug)]
pub struct Launched {
    /// 瀏覽器子程序。
    pub child: Child,
    /// 已通過本機探索檢查的位址。
    pub endpoint: Endpoint,
}

/// 瀏覽器層級的 CDP 連線，逐一送出命令並保留收到的事件。
pub struct Cdp {
    ws: WebSocket<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    events: VecDeque<Value>,
}

impl fmt::Debug for Cdp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cdp")
            .field("pending_events", &self.events.len())
            .finish_non_exhaustive()
    }
}

pub(crate) fn browser_error(message: impl Into<String>) -> Error {
    Error::Browser(message.into())
}

fn local_uri(url: &str, schemes: &[&str]) -> Option<Uri> {
    // Uri 會忽略片段，必須在解析前排除。
    if url.contains('#') {
        return None;
    }
    let uri: Uri = url.parse().ok()?;
    let authority = uri.authority()?;
    let host = authority.host();
    if !schemes.contains(&uri.scheme_str()?)
        || authority.as_str().contains('@')
        || !(host.eq_ignore_ascii_case("localhost") || matches!(host, "127.0.0.1" | "[::1]"))
        || (authority.as_str().len() > host.len()
            && !authority.port_u16().is_some_and(|port| port != 0))
    {
        return None;
    }
    Some(uri)
}

fn discovery_uri(url: &str) -> Result<Uri> {
    local_uri(url, &["http", "https"])
        .filter(|uri| uri.path() == "/" && uri.query().is_none())
        .ok_or_else(|| browser_error("CDP 位址需為本機 HTTP(S) 來源，例如 http://127.0.0.1:9222"))
}

fn websocket_uri(url: &str) -> Result<Uri> {
    local_uri(url, &["ws", "wss"])
        .ok_or_else(|| browser_error("未取得有效的本機 webSocketDebuggerUrl"))
}

fn active_port(contents: &str) -> Result<Uri> {
    let mut lines = contents.lines().map(str::trim);
    if let (Some(port), Some(path)) = (lines.next(), lines.next())
        && let Ok(port) = port.parse::<u16>()
        && port != 0
        && let Some(id) = path.strip_prefix("/devtools/browser/")
        && !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return websocket_uri(&format!("ws://127.0.0.1:{port}{path}"));
    }
    Err(browser_error(
        "DevToolsActivePort 格式不正確，需包含連接埠與瀏覽器 WebSocket 路徑",
    ))
}

fn local_addresses(uri: &Uri) -> Option<([SocketAddr; 2], usize)> {
    let port = uri.port_u16().unwrap_or(match uri.scheme_str()? {
        "http" | "ws" => 80,
        "https" | "wss" => 443,
        _ => return None,
    });
    let ipv4 = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let ipv6 = SocketAddr::from((Ipv6Addr::LOCALHOST, port));
    match uri.host()? {
        "127.0.0.1" => Some(([ipv4, ipv6], 1)),
        "[::1]" => Some(([ipv6, ipv4], 1)),
        host if host.eq_ignore_ascii_case("localhost") => Some(([ipv4, ipv6], 2)),
        _ => None,
    }
}

#[derive(Debug)]
struct LoopbackResolver;

impl Resolver for LoopbackResolver {
    fn resolve(
        &self,
        uri: &Uri,
        _config: &ureq::config::Config,
        _timeout: NextTimeout,
    ) -> std::result::Result<ResolvedSocketAddrs, ureq::Error> {
        let (addresses, count) = local_addresses(uri).ok_or(ureq::Error::HostNotFound)?;
        let mut resolved = self.empty();
        for address in addresses.into_iter().take(count) {
            resolved.push(address);
        }
        Ok(resolved)
    }
}

fn discover(url: &str, timeout: Duration) -> Result<Uri> {
    let uri = discovery_uri(url)?;
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(timeout))
        .build();
    let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), LoopbackResolver);
    let mut response = agent
        .get(format!(
            "{}/json/version",
            uri.to_string().trim_end_matches('/')
        ))
        .call()
        .map_err(|error| browser_error(format!("無法連接本機 CDP 位址：{error}")))?;
    if !response.status().is_success() {
        return Err(browser_error(format!(
            "CDP /json/version 回傳 HTTP {}",
            response.status()
        )));
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .map_err(|error| browser_error(format!("無法讀取 CDP /json/version：{error}")))?;
    let metadata: Value = serde_json::from_str(&body)
        .map_err(|error| browser_error(format!("CDP /json/version 回應格式錯誤：{error}")))?;
    let url = metadata["webSocketDebuggerUrl"]
        .as_str()
        .ok_or_else(|| browser_error("CDP /json/version 缺少 webSocketDebuggerUrl"))?;
    websocket_uri(url)
}

/// 連上本機 CDP，並以偵錯連接埠作為 WebSocket Origin。
///
/// # Errors
///
/// 位址、探索檔案或握手有誤時回傳瀏覽器錯誤。
pub fn connect(endpoint: &Endpoint) -> Result<Cdp> {
    let uri = match endpoint {
        Endpoint::Url(url) => discover(url, CONNECT_TIMEOUT)?,
        Endpoint::ProfileDir(profile) => {
            let path = profile.join("DevToolsActivePort");
            let contents = fs::read_to_string(&path).map_err(|error| {
                browser_error(format!(
                    "無法讀取 {}：{error}。固定 9222 埠請指定 --cdp-url http://127.0.0.1:9222",
                    path.display()
                ))
            })?;
            active_port(&contents)?
        }
    };
    let authority = uri
        .authority()
        .ok_or_else(|| browser_error("CDP WebSocket 缺少主機"))?;
    let origin = HeaderValue::from_str(&format!("http://{authority}"))
        .map_err(|_| browser_error("CDP WebSocket Origin 格式不正確"))?;
    let mut request = uri
        .clone()
        .into_client_request()
        .map_err(|_| browser_error("無法建立 CDP WebSocket 請求"))?;
    request
        .headers_mut()
        .insert(tungstenite::http::header::ORIGIN, origin);

    let (addresses, count) =
        local_addresses(&uri).ok_or_else(|| browser_error("CDP WebSocket 主機不是本機"))?;
    let stream = addresses
        .into_iter()
        .take(count)
        .find_map(|address| TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).ok())
        .ok_or_else(|| browser_error("無法連接本機 CDP WebSocket"))?;
    stream
        .set_read_timeout(Some(CONNECT_TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(CONNECT_TIMEOUT)))
        .map_err(|error| browser_error(format!("無法設定 CDP WebSocket 逾時：{error}")))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE));
    let (ws, _) = tungstenite::client_tls_with_config(request, stream, Some(config), None)
        .map_err(|_| browser_error("CDP WebSocket 握手失敗，請檢查瀏覽器的偵錯埠與 Origin 設定"))?;
    Ok(Cdp {
        ws,
        next_id: 0,
        events: VecDeque::new(),
    })
}

pub(crate) fn deadline_after(duration: Duration) -> Result<Instant> {
    Instant::now()
        .checked_add(duration)
        .ok_or_else(|| browser_error("CDP 等待時間超出範圍"))
}

impl Cdp {
    /// 送出一個 CDP 命令，等待同 ID 的結果，期間保留所有事件。
    ///
    /// # Errors
    ///
    /// 命令被拒絕、連線中斷或逾時時回傳瀏覽器錯誤。
    pub fn send(&mut self, method: &str, params: Value, session_id: Option<&str>) -> Result<Value> {
        let response = self
            .request(method, params, session_id, deadline_after(COMMAND_TIMEOUT)?)?
            .ok_or_else(|| browser_error(format!("等待 CDP {method} 逾時，操作結果未確認")))?;
        command_result(method, response)
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        session_id: Option<&str>,
        deadline: Instant,
    ) -> Result<Option<Value>> {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        let id = self
            .next_id
            .checked_add(1)
            .ok_or_else(|| browser_error("CDP 命令編號已用完"))?;
        self.next_id = id;
        let mut command = json!({"id": id, "method": method, "params": params});
        if let Some(session_id) = session_id {
            command["sessionId"] = json!(session_id);
        }
        self.tcp()?
            .set_write_timeout(Some(remaining))
            .map_err(|error| browser_error(format!("無法設定 CDP 寫入逾時：{error}")))?;
        self.ws
            .send(Message::Text(command.to_string().into()))
            .map_err(|_| browser_error(format!("無法送出 CDP {method}，操作結果未確認")))?;
        while let Some(message) = self.read_until(deadline)? {
            if message["id"].as_u64() == Some(id) {
                return Ok(Some(message));
            }
            self.queue_event(message);
        }
        Ok(None)
    }

    /// 取出收到的事件，並在指定時間內繼續讀取；零秒只取佇列。
    ///
    /// # Errors
    ///
    /// 連線讀取失敗或事件格式有誤時回傳瀏覽器錯誤。
    pub fn drain(&mut self, duration: Duration) -> Result<Vec<Value>> {
        let deadline = deadline_after(duration)?;
        while let Some(message) = self.read_until(deadline)? {
            self.queue_event(message);
        }
        Ok(self.events.drain(..).collect())
    }

    fn tcp(&self) -> Result<&TcpStream> {
        match self.ws.get_ref() {
            MaybeTlsStream::Plain(stream) => Ok(stream),
            MaybeTlsStream::Rustls(stream) => Ok(&stream.sock),
            _ => Err(browser_error("無法設定 CDP 傳輸逾時")),
        }
    }

    fn queue_event(&mut self, message: Value) {
        if message.get("id").is_none() && message["method"].is_string() {
            self.events.push_back(message);
        }
    }

    fn read_until(&mut self, deadline: Instant) -> Result<Option<Value>> {
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            self.tcp()?
                .set_read_timeout(Some(remaining))
                .map_err(|error| browser_error(format!("無法設定 CDP 讀取逾時：{error}")))?;
            match self.ws.read() {
                Ok(Message::Text(text)) => {
                    return serde_json::from_str(&text)
                        .map(Some)
                        .map_err(|error| browser_error(format!("CDP 訊息格式錯誤：{error}")));
                }
                Ok(Message::Close(_)) => return Err(browser_error("瀏覽器已關閉 CDP 連線")),
                Ok(_) => {}
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Ok(None);
                }
                Err(_) => return Err(browser_error("CDP WebSocket 讀取失敗")),
            }
        }
    }
}

fn command_result(method: &str, mut response: Value) -> Result<Value> {
    if let Some(error) = response.get("error") {
        let code = error["code"].as_i64().unwrap_or_default();
        return Err(browser_error(format!("CDP {method} 失敗（代碼 {code}）")));
    }
    response
        .as_object_mut()
        .and_then(|object| object.remove("result"))
        .ok_or_else(|| browser_error(format!("CDP {method} 缺少執行結果")))
}

pub(crate) fn create_page(cdp: &mut Cdp) -> Result<Value> {
    Ok(cdp.send("Target.createTarget", json!({"url": "about:blank"}), None)?["targetId"].take())
}

pub(crate) fn attach_page(cdp: &mut Cdp, target: &Value) -> Result<String> {
    let target = target
        .as_str()
        .ok_or_else(|| browser_error("CDP 缺少分頁 targetId"))?;
    let result = cdp.send(
        "Target.attachToTarget",
        json!({"targetId": target, "flatten": true}),
        None,
    )?;
    result["sessionId"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| browser_error("CDP 缺少分頁 sessionId"))
}

fn same_page(site: Site, url: &str) -> bool {
    let parse = |value: &str| value.split('#').next()?.parse::<Uri>().ok();
    let (Some(expected), Some(actual)) = (parse(site.page()), parse(url)) else {
        return false;
    };
    actual.scheme() == expected.scheme()
        && actual.authority() == expected.authority()
        && actual.path() == expected.path()
}

fn find_or_create_page(cdp: &mut Cdp, site: Site) -> Result<(String, bool)> {
    let result = cdp.send("Target.getTargets", json!({}), None)?;
    let targets = result["targetInfos"]
        .as_array()
        .ok_or_else(|| browser_error("CDP 缺少分頁清單"))?;
    if let Some(target) = targets.iter().find(|target| {
        target["type"] == "page"
            && target["url"]
                .as_str()
                .is_some_and(|url| same_page(site, url))
    }) {
        return Ok((attach_page(cdp, &target["targetId"])?, false));
    }
    let target = create_page(cdp)?;
    Ok((attach_page(cdp, &target)?, true))
}

fn navigate(cdp: &mut Cdp, session: &str, site: Site) -> Result<()> {
    let result = cdp.send("Page.navigate", json!({"url": site.page()}), Some(session))?;
    if result.get("errorText").is_some() || result["isDownload"] == true {
        return Err(browser_error("瀏覽器無法載入活動頁"));
    }
    // 雜湊路由可能只改網址，重新載入才會讓頁面重新讀取 cookie。
    if result.get("loaderId").is_none() {
        cdp.send("Page.reload", json!({}), Some(session))?;
    }
    Ok(())
}

fn form_decode(value: &str) -> Option<String> {
    let mut out = Vec::with_capacity(value.len());
    let mut bytes = value.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'+' => b' ',
            b'%' => {
                let high = char::from(bytes.next()?).to_digit(16)?;
                let low = char::from(bytes.next()?).to_digit(16)?;
                u8::try_from(high * 16 + low).ok()?
            }
            _ => byte,
        });
    }
    String::from_utf8(out).ok()
}

fn mint_token(url: &str) -> Option<String> {
    let (base, query) = url.split('#').next()?.split_once('?')?;
    if base.strip_prefix(API)? != MINT_PATH {
        return None;
    }
    query
        .split('&')
        .filter_map(|param| param.split_once('='))
        .find_map(|(key, value)| {
            if form_decode(key)?.as_str() == "roleInfoToken" {
                form_decode(value).filter(|token| !token.is_empty())
            } else {
                None
            }
        })
}

fn storage_token(raw: &str) -> Option<String> {
    let entries: serde_json::Map<String, Value> = serde_json::from_str(raw).ok()?;
    let now = SystemClock.now();
    entries.into_iter().find_map(|(key, value)| {
        let value = value.as_str()?;
        // 專用瀏覽器資料會保留舊登入；過期的角色憑證不能拿來簽發。
        if key.ends_with("_roleToken")
            && value.starts_with("eyJ")
            && token::payload(value)?.contains_key("roleId")
            && !token::is_expired(value, now)
        {
            Some(value.to_owned())
        } else {
            None
        }
    })
}

fn page_origin(site: Site) -> Result<String> {
    let uri: Uri = site
        .page()
        .split('#')
        .next()
        .unwrap_or_default()
        .parse()
        .map_err(|_| browser_error("活動頁網址格式不正確"))?;
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return Err(browser_error("活動頁網址缺少來源"));
    };
    Ok(format!("{scheme}://{authority}"))
}

pub(crate) fn evaluate(
    cdp: &mut Cdp,
    session: &str,
    expression: &str,
    deadline: Instant,
) -> Result<Option<Value>> {
    let response = cdp.request(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true}),
        Some(session),
        deadline,
    )?;
    let Some(response) = response else {
        return Ok(None);
    };
    // 導頁時舊的 JavaScript 執行環境可能已消失，而新的還沒建立。
    let context_unavailable = response["error"]["code"] == -32000
        && matches!(
            response["error"]["message"].as_str(),
            Some("Cannot find default execution context" | "Execution context was destroyed.")
        );
    if context_unavailable {
        return Ok(None);
    }
    let mut result = command_result("Runtime.evaluate", response)?;
    if result.get("exceptionDetails").is_some() {
        return Err(browser_error("活動頁 JavaScript 執行失敗"));
    }
    Ok(result["result"].get_mut("value").map(Value::take))
}

fn read_role_cookie(cdp: &mut Cdp) -> Result<Option<String>> {
    let result = cdp.send("Storage.getCookies", json!({}), None)?;
    let cookies = result["cookies"]
        .as_array()
        .ok_or_else(|| browser_error("CDP 缺少 cookie 清單"))?;
    Ok(cookies
        .iter()
        .filter(|cookie| {
            cookie["name"] == ROLE_COOKIE
                && cookie["domain"].as_str().is_some_and(|domain| {
                    let domain = domain.trim_start_matches('.');
                    domain == "swordofjustice.com" || domain.ends_with(COOKIE_DOMAIN)
                })
        })
        .filter_map(|cookie| cookie["value"].as_str())
        .find(|value| !value.is_empty())
        .map(str::to_owned))
}

/// 開啟活動分頁，等待使用者手動完成登入、驗證與角色綁定。
///
/// # Errors
///
/// 分頁或 CDP 操作失敗時回傳瀏覽器錯誤。等待期間無角色憑證時回傳 `Ok(None)`。
pub fn capture(
    cdp: &mut Cdp,
    site: Site,
    wait: Duration,
    out: &mut dyn FnMut(&str),
) -> Result<Option<Captured>> {
    let target = create_page(cdp)?;
    let session = attach_page(cdp, &target)?;
    for method in ["Network.enable", "Page.enable", "Runtime.enable"] {
        cdp.send(method, json!({}), Some(&session))?;
    }
    navigate(cdp, &session, site)?;
    out(&format!("已開啟：{}", site.page()));
    out("請在該分頁手動完成登入、驗證與角色綁定（工具不會繞過驗證）。");
    out(&format!(
        "監看封包中，最多等待 {} 秒 ...",
        wait.as_secs_f64()
    ));

    let origin = page_origin(site)?;
    let expression =
        format!("location.origin === {origin:?} ? JSON.stringify(localStorage) : null");
    let deadline = deadline_after(wait)?;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let events = cdp.drain(remaining.min(POLL_INTERVAL))?;
        let mut role_info_token = None;
        for event in events {
            if event["sessionId"] != session || event["method"] != "Network.requestWillBeSent" {
                continue;
            }
            if let Some(url) = event["params"]["request"]["url"].as_str() {
                if let Some(value) = mint_token(url) {
                    role_info_token = Some(value);
                    out("  [封包] roleInfoToken 已擷取");
                } else if url.starts_with(API) && url.contains("/common_role/rolelist") {
                    out("  [封包] 角色清單請求出現");
                }
            }
        }
        if role_info_token.is_none() {
            if Instant::now() >= deadline {
                break;
            }
            let reply = evaluate(cdp, &session, &expression, deadline)?;
            role_info_token = reply
                .as_ref()
                .and_then(Value::as_str)
                .and_then(storage_token);
            if role_info_token.is_some() {
                out("  [頁面] 已從 localStorage 取得 roleInfoToken");
            }
        }
        if let Some(role_info_token) = role_info_token {
            let role_cookie = read_role_cookie(cdp)?;
            return Ok(Some(Captured {
                role_info_token,
                role_cookie,
            }));
        }
    }
    out("未擷取到 roleInfoToken。請確認已在頁面上完成綁定，或增加 --wait 秒數。");
    Ok(None)
}

fn account_cookie(value: &str, expires: Option<u64>) -> Value {
    let mut cookie = json!({
        "name": ACCOUNT_COOKIE, "value": value, "domain": COOKIE_DOMAIN,
        "path": "/", "secure": true, "httpOnly": true,
    });
    if let Some(expires) = expires {
        cookie["expires"] = json!(expires);
    }
    json!({"cookies": [cookie]})
}

/// 將活動 account token 寫入瀏覽器並重新載入活動頁。
///
/// # Errors
///
/// token 為空、瀏覽器拒絕寫入或分頁操作失敗時回傳瀏覽器錯誤。
pub fn inject_account_token(cdp: &mut Cdp, site: Site, account_token: &str) -> Result<()> {
    if account_token.trim().is_empty() {
        return Err(browser_error("缺少可寫入瀏覽器的 account token"));
    }
    let (session, _) = find_or_create_page(cdp, site)?;
    cdp.send(
        "Storage.setCookies",
        account_cookie(account_token, None),
        None,
    )?;
    navigate(cdp, &session, site)
}

/// 清除活動 account cookie 與角色登入快取，再重新載入活動頁。
///
/// # Errors
///
/// cookie、登入快取或分頁操作失敗時回傳瀏覽器錯誤。
pub fn clear_login(cdp: &mut Cdp, site: Site) -> Result<()> {
    let (session, created) = find_or_create_page(cdp, site)?;
    if created {
        navigate(cdp, &session, site)?;
    }
    let origin = page_origin(site)?;
    let deadline = deadline_after(COMMAND_TIMEOUT)?;
    let ready = format!("location.origin === {origin:?}");
    loop {
        let reply = evaluate(cdp, &session, &ready, deadline)?;
        if reply == Some(Value::Bool(true)) {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(browser_error("等待活動頁載入逾時，無法清除瀏覽器登入"));
        }
        thread::sleep(remaining.min(POLL_INTERVAL));
    }
    cdp.send(
        "Storage.setCookies",
        account_cookie("deleted", Some(1)),
        None,
    )?;
    let clear = format!(
        "(() => {{
            if (location.origin !== {origin:?}) return false;
            for (const key of Object.keys(localStorage)) {{
                if (/roleToken|loginAid/i.test(key)) localStorage.removeItem(key);
            }}
            return true;
        }})()"
    );
    let reply = evaluate(cdp, &session, &clear, deadline_after(COMMAND_TIMEOUT)?)?;
    if reply != Some(Value::Bool(true)) {
        return Err(browser_error("無法確認活動頁的登入快取已清除"));
    }
    navigate(cdp, &session, site)
}

/// 從 Windows 安裝目錄或 Linux 的 PATH 尋找瀏覽器執行檔。
#[must_use]
pub fn find_browser(kind: BrowserKind) -> Option<PathBuf> {
    if cfg!(windows) {
        let relative = match kind {
            BrowserKind::Edge => "Microsoft/Edge/Application/msedge.exe",
            BrowserKind::Chrome => "Google/Chrome/Application/chrome.exe",
        };
        [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "LOCALAPPDATA",
        ]
        .into_iter()
        .filter_map(env::var_os)
        .map(|directory| PathBuf::from(directory).join(relative))
        .find(|path| path.is_file())
    } else {
        let names: &[&str] = match kind {
            BrowserKind::Edge => &["microsoft-edge", "microsoft-edge-stable"],
            BrowserKind::Chrome => &["google-chrome", "google-chrome-stable", "chromium"],
        };
        let path = env::var_os("PATH")?;
        for directory in env::split_paths(&path) {
            if let Some(executable) = names.iter().map(|name| directory.join(name)).find(|path| {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    path.metadata().is_ok_and(|entry| {
                        entry.is_file() && entry.permissions().mode() & 0o111 != 0
                    })
                }
                #[cfg(not(unix))]
                path.is_file()
            }) {
                return Some(executable);
            }
        }
        None
    }
}

/// 以專用的非預設資料目錄啟動指定瀏覽器，等候本機 CDP 可用。
///
/// # Errors
///
/// 使用無效連接埠或網址，或瀏覽器無法啟動、偵錯埠未就緒時回傳瀏覽器錯誤。
pub fn launch(
    kind: BrowserKind,
    executable: &Path,
    profile_dir: &Path,
    port: u16,
    url: &str,
) -> Result<Launched> {
    if port == 0 || profile_dir.as_os_str().is_empty() {
        return Err(browser_error("請指定專用瀏覽器資料目錄及非零的 CDP 連接埠"));
    }
    let page = url
        .split('#')
        .next()
        .and_then(|url| url.parse::<Uri>().ok())
        .filter(|uri| matches!(uri.scheme_str(), Some("http" | "https")) && uri.host().is_some());
    if page.is_none() && url != "about:blank" {
        return Err(browser_error("瀏覽器啟動頁需為 HTTP(S) 網址或 about:blank"));
    }
    TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|error| browser_error(format!("本機 CDP 連接埠 {port} 無法使用：{error}")))?;
    let profile_dir = std::path::absolute(profile_dir)
        .map_err(|error| browser_error(format!("無法解析瀏覽器資料目錄：{error}")))?;
    let mut profile_arg = std::ffi::OsString::from("--user-data-dir=");
    profile_arg.push(profile_dir.as_os_str());
    let origin = format!("http://127.0.0.1:{port}");
    let mut child = Command::new(executable)
        .arg(profile_arg)
        .arg(format!("--remote-debugging-port={port}"))
        .arg(format!(
            "--remote-allow-origins={origin},http://localhost:{port}"
        ))
        .args(["--no-first-run", url])
        .spawn()
        .map_err(|error| browser_error(format!("無法啟動 {kind:?}：{error}")))?;
    let deadline = deadline_after(COMMAND_TIMEOUT)?;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|error| browser_error(format!("無法檢查瀏覽器程序：{error}")))?
        {
            return Err(browser_error(format!(
                "{kind:?} 在 CDP 就緒前已結束（{status}）"
            )));
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(browser_error(format!(
                "等待 {kind:?} 的本機 CDP 連接埠 {port} 就緒逾時"
            )));
        }
        if discover(&origin, remaining.min(Duration::from_secs(1)))
            .is_ok_and(|uri| uri.scheme_str() == Some("ws") && uri.port_u16() == Some(port))
        {
            return Ok(Launched {
                child,
                endpoint: Endpoint::Url(origin),
            });
        }
        thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(POLL_INTERVAL),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::thread::JoinHandle;

    use tungstenite::handshake::server::{Request, Response};

    use super::*;

    const TEST_ROLE_TOKEN: &str =
        "eyJhbGciOiJub25lIn0.eyJyb2xlSWQiOiJ0ZXN0IiwiZXhwIjo0MTAyNDQ0ODAwfQ.mock";

    #[test]
    fn local_addresses_only() {
        for url in [
            "http://127.0.0.1:9222",
            "https://localhost/",
            "http://[::1]:9222",
        ] {
            assert!(discovery_uri(url).is_ok(), "{url}");
        }
        for url in [
            "http://0.0.0.0:9222",
            "https://localhost.example",
            "http://user@localhost",
            "http://@localhost",
            "http://localhost:invalid",
            "http://localhost:0",
            "http://localhost:",
            "http://localhost/json/version",
            "http://localhost/?",
            "http://localhost?",
            "http://localhost/#",
            "http://127.1",
            "http://127.0.0.2",
            "ftp://localhost",
        ] {
            assert!(discovery_uri(url).is_err(), "{url}");
        }
        assert!(websocket_uri("ws://[::1]:9222/devtools/browser/mock").is_ok());
        assert!(websocket_uri("ws://localhost.evil.test/devtools/browser/mock").is_err());
        assert!(websocket_uri("ws://user:pass@127.0.0.1/devtools/browser/mock").is_err());
    }

    #[test]
    fn parses_devtools_active_port() {
        let uri = active_port("9222\r\n/devtools/browser/mock-id\r\n")
            .expect("有效的 DevToolsActivePort");
        assert_eq!(uri, "ws://127.0.0.1:9222/devtools/browser/mock-id");
        for contents in [
            "9222",
            "0\n/devtools/browser/test",
            "99999\n/devtools/browser/test",
            "9222\n//remote.test/devtools/browser/mock",
            "9222\n/devtools/page/mock",
        ] {
            assert!(active_port(contents).is_err(), "{contents:?}");
        }
    }

    #[test]
    fn extracts_only_role_jwt_from_storage() {
        let raw = json!({
            "bad_roleToken": "eyJbad",
            "expired_roleToken": "eyJhbGciOiJub25lIn0.eyJyb2xlSWQiOiJvbGQiLCJleHAiOjF9.mock",
            "no_role_id_roleToken": "eyJhbGciOiJub25lIn0.eyJleHAiOjF9.mock",
            "numeric_roleToken": 123,
            "site_roleToken": TEST_ROLE_TOKEN,
        });
        assert_eq!(
            storage_token(&raw.to_string()).as_deref(),
            Some(TEST_ROLE_TOKEN)
        );
        assert_eq!(
            storage_token(&json!({"site_otherToken": TEST_ROLE_TOKEN}).to_string()),
            None
        );
        assert_eq!(storage_token("invalid"), None);
    }

    #[test]
    fn extracts_mint_query_from_exact_api_path() {
        let url =
            format!("{API}{MINT_PATH}?activityName=test&role%49nfoToken=a%2Bb%2Fc%3D#ignored");
        assert_eq!(mint_token(&url).as_deref(), Some("a+b/c="));
        assert_eq!(
            mint_token(&format!("{API}{MINT_PATH}?roleInfoToken=")),
            None
        );
        assert_eq!(
            mint_token(&format!("{API}{MINT_PATH}/other?roleInfoToken=mock")),
            None
        );
        assert_eq!(
            mint_token(&format!(
                "https://example.test{MINT_PATH}?roleInfoToken=mock"
            )),
            None
        );
        assert_eq!(
            mint_token(&format!("{API}{MINT_PATH}#?roleInfoToken=mock")),
            None
        );
    }

    fn mock_cdp(
        handler: impl FnOnce(&mut WebSocket<TcpStream>) + Send + 'static,
    ) -> (Endpoint, JoinHandle<()>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("綁定假 CDP 埠");
        let address = listener.local_addr().expect("讀取假 CDP 埠");
        let worker = thread::spawn(move || {
            let (mut http, _) = listener.accept().expect("接受 CDP 探索請求");
            http.set_read_timeout(Some(CONNECT_TIMEOUT))
                .expect("設定 HTTP 讀取逾時");
            let mut reader = BufReader::new(&http);
            let mut line = String::new();
            reader.read_line(&mut line).expect("讀取 HTTP 請求列");
            assert_eq!(line, "GET /json/version HTTP/1.1\r\n");
            loop {
                line.clear();
                assert!(
                    reader.read_line(&mut line).expect("讀取 HTTP 標頭") != 0,
                    "缺少 HTTP 標頭結尾"
                );
                if line == "\r\n" {
                    break;
                }
            }
            let body =
                json!({"webSocketDebuggerUrl": format!("ws://{address}/devtools/browser/mock")});
            let body = body.to_string();
            write!(http, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                .expect("回傳假 CDP 探索結果");
            drop(http);

            let (stream, _) = listener.accept().expect("接受 CDP WebSocket");
            stream
                .set_read_timeout(Some(CONNECT_TIMEOUT))
                .expect("設定 WebSocket 讀取逾時");
            stream
                .set_write_timeout(Some(CONNECT_TIMEOUT))
                .expect("設定 WebSocket 寫入逾時");
            let mut ws =
                tungstenite::accept_hdr(stream, |request: &Request, response: Response| {
                    assert_eq!(request.uri().path(), "/devtools/browser/mock");
                    assert_eq!(request.headers()["origin"], format!("http://{address}"));
                    Ok(response)
                })
                .expect("完成假 CDP WebSocket 握手");
            handler(&mut ws);
        });
        (Endpoint::Url(format!("http://{address}")), worker)
    }

    fn expect_command(ws: &mut WebSocket<TcpStream>, method: &str, session: Option<&str>) -> Value {
        let message = ws.read().expect("讀取 CDP 命令");
        let command: Value =
            serde_json::from_str(message.to_text().expect("命令為文字")).expect("命令為 JSON");
        assert_eq!(command["method"], method);
        assert_eq!(command["sessionId"].as_str(), session);
        command
    }

    fn emit(ws: &mut WebSocket<TcpStream>, value: Value) {
        ws.send(Message::Text(value.to_string().into()))
            .expect("送出假 CDP 訊息");
    }

    fn respond(ws: &mut WebSocket<TcpStream>, command: &Value, result: Value) {
        emit(ws, json!({"id": command["id"], "result": result}));
    }

    fn capture_navigation(ws: &mut WebSocket<TcpStream>) -> Value {
        let command = expect_command(ws, "Target.createTarget", None);
        assert_eq!(command["params"]["url"], "about:blank");
        respond(ws, &command, json!({"targetId": "tab"}));
        let command = expect_command(ws, "Target.attachToTarget", None);
        assert_eq!(
            command["params"],
            json!({"targetId": "tab", "flatten": true})
        );
        respond(ws, &command, json!({"sessionId": "capture"}));
        for method in ["Network.enable", "Page.enable", "Runtime.enable"] {
            let command = expect_command(ws, method, Some("capture"));
            respond(ws, &command, json!({}));
        }
        let command = expect_command(ws, "Page.navigate", Some("capture"));
        assert_eq!(command["params"]["url"], Site::Vip.page());
        command
    }

    #[test]
    fn waits_for_matching_response_and_preserves_events() -> Result<()> {
        let (endpoint, worker) = mock_cdp(|ws| {
            let command = expect_command(ws, "Browser.getVersion", None);
            emit(ws, json!({"id": 99, "result": {"product": "wrong"}}));
            emit(
                ws,
                json!({"method": "Target.targetCreated", "params": {"targetInfo": {"targetId": "mock"}}}),
            );
            respond(ws, &command, json!({"product": "mock"}));
        });
        let mut cdp = connect(&endpoint)?;
        assert_eq!(
            cdp.send("Browser.getVersion", json!({}), None)?["product"],
            "mock"
        );
        let events = cdp.drain(Duration::ZERO)?;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["method"], "Target.targetCreated");
        worker.join().expect("假 CDP 伺服器完成");
        Ok(())
    }

    #[test]
    fn captures_matching_session_mint_event_and_role_cookie() -> Result<()> {
        let (endpoint, worker) = mock_cdp(|ws| {
            let command = capture_navigation(ws);
            for (session, token) in [("capture", "mock%2Btoken"), ("unrelated", "wrong")] {
                emit(
                    ws,
                    json!({
                        "sessionId": session,
                        "method": "Network.requestWillBeSent",
                        "params": {"request": {"url": format!("{API}{MINT_PATH}?roleInfoToken={token}")}},
                    }),
                );
            }
            respond(ws, &command, json!({"loaderId": "initial"}));
            let command = expect_command(ws, "Storage.getCookies", None);
            respond(
                ws,
                &command,
                json!({"cookies": [
                    {"name": ROLE_COOKIE, "domain": "other.test", "value": "wrong"},
                    {"name": ROLE_COOKIE, "domain": ".swordofjustice.com", "value": "mock-cookie"},
                ]}),
            );
        });
        let mut cdp = connect(&endpoint)?;
        let mut messages = Vec::new();
        let found = capture(
            &mut cdp,
            Site::Vip,
            Duration::from_secs(2),
            &mut |message| {
                messages.push(message.to_owned());
            },
        )?
        .expect("取得擷取結果");
        assert_eq!(found.role_info_token, "mock+token");
        assert_eq!(found.role_cookie.as_deref(), Some("mock-cookie"));
        assert!(
            messages
                .iter()
                .any(|message| message.contains("手動完成登入"))
        );
        assert!(
            messages
                .iter()
                .all(|message| !message.contains("mock+token"))
        );
        worker.join().expect("假 CDP 伺服器完成");
        Ok(())
    }

    #[test]
    fn captures_local_storage_after_navigation_replaces_context() -> Result<()> {
        let (endpoint, worker) = mock_cdp(|ws| {
            let command = capture_navigation(ws);
            respond(ws, &command, json!({"loaderId": "initial"}));
            let command = expect_command(ws, "Runtime.evaluate", Some("capture"));
            emit(
                ws,
                json!({
                    "id": command["id"],
                    "error": {"code": -32000, "message": "Cannot find default execution context"},
                }),
            );
            let command = expect_command(ws, "Runtime.evaluate", Some("capture"));
            assert!(
                command["params"]["expression"]
                    .as_str()
                    .is_some_and(|expr| {
                        expr.contains("https://www.swordofjustice.com")
                            && expr.contains("JSON.stringify(localStorage)")
                    })
            );
            let storage = json!({"test_roleToken": TEST_ROLE_TOKEN}).to_string();
            respond(ws, &command, json!({"result": {"value": storage}}));
            let command = expect_command(ws, "Storage.getCookies", None);
            respond(ws, &command, json!({"cookies": []}));
        });
        let found = capture(
            &mut connect(&endpoint)?,
            Site::Vip,
            Duration::from_secs(3),
            &mut |_| {},
        )?
        .expect("從 localStorage 取得角色憑證");
        assert_eq!(found.role_info_token, TEST_ROLE_TOKEN);
        assert_eq!(found.role_cookie, None);
        worker.join().expect("假 CDP 伺服器完成");
        Ok(())
    }

    fn existing_tab(ws: &mut WebSocket<TcpStream>) {
        let command = expect_command(ws, "Target.getTargets", None);
        respond(
            ws,
            &command,
            json!({"targetInfos": [
                {"type": "page", "targetId": "other", "url": Site::Vip.page().replace("www.swordofjustice.com", "other.test")},
                {"type": "page", "targetId": "correct", "url": Site::Vip.page()},
            ]}),
        );
        let command = expect_command(ws, "Target.attachToTarget", None);
        assert_eq!(command["params"]["targetId"], "correct");
        respond(ws, &command, json!({"sessionId": "tab"}));
    }

    #[test]
    fn injects_secure_account_cookie_then_reloads_same_document() -> Result<()> {
        let (endpoint, worker) = mock_cdp(|ws| {
            existing_tab(ws);
            let command = expect_command(ws, "Storage.setCookies", None);
            assert_eq!(
                command["params"],
                json!({"cookies": [{
                    "name": ACCOUNT_COOKIE, "value": "fake-account", "domain": ".swordofjustice.com",
                    "path": "/", "secure": true, "httpOnly": true,
                }]})
            );
            respond(ws, &command, json!({}));
            let command = expect_command(ws, "Page.navigate", Some("tab"));
            assert_eq!(command["params"]["url"], Site::Vip.page());
            respond(ws, &command, json!({"frameId": "same-document"}));
            let command = expect_command(ws, "Page.reload", Some("tab"));
            respond(ws, &command, json!({}));
        });
        inject_account_token(&mut connect(&endpoint)?, Site::Vip, "fake-account")?;
        worker.join().expect("假 CDP 伺服器完成");
        Ok(())
    }

    #[test]
    fn clears_only_activity_login_state_then_navigates() -> Result<()> {
        let (endpoint, worker) = mock_cdp(|ws| {
            existing_tab(ws);
            let command = expect_command(ws, "Runtime.evaluate", Some("tab"));
            assert_eq!(
                command["params"]["expression"],
                "location.origin === \"https://www.swordofjustice.com\""
            );
            respond(ws, &command, json!({"result": {"value": true}}));

            let command = expect_command(ws, "Storage.setCookies", None);
            assert_eq!(command["params"]["cookies"][0]["name"], ACCOUNT_COOKIE);
            assert_eq!(command["params"]["cookies"][0]["expires"], 1);
            respond(ws, &command, json!({}));
            let command = expect_command(ws, "Runtime.evaluate", Some("tab"));
            let expression = command["params"]["expression"]
                .as_str()
                .expect("登出程式為字串");
            assert!(expression.contains("/roleToken|loginAid/i"));
            assert!(expression.contains("localStorage.removeItem(key)"));
            respond(ws, &command, json!({"result": {"value": true}}));
            let command = expect_command(ws, "Page.navigate", Some("tab"));
            assert_eq!(command["params"]["url"], Site::Vip.page());
            respond(ws, &command, json!({"loaderId": "reload"}));
        });
        clear_login(&mut connect(&endpoint)?, Site::Vip)?;
        worker.join().expect("假 CDP 伺服器完成");
        Ok(())
    }
}
