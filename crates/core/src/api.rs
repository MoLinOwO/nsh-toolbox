//! 活動 API 請求、account token 簽發與登出。

use std::sync::Arc;

use chrono::{DateTime, FixedOffset};
use serde_json::{Map, Value};

use crate::clock::{Clock, SystemClock};
use crate::error::{Error, Result};
use crate::http::{Method, Request, Transport, UreqTransport};
use crate::site::{API, Site};
use crate::store::Session;
use crate::token;

/// 活動共用登入的 account token cookie 名稱。
pub const ACCOUNT_COOKIE: &str = "nshmhmt_common_h5_account_token";
/// 角色資訊 cookie 名稱。
pub const ROLE_COOKIE: &str = "gdxidpyhxdE";
/// 共用帳號資訊路徑，位於 [`API`] 根目錄。
pub const LOGIN_INFO_PATH: &str = "/public/nshm/common_activity_auth/login/info/account";
pub(crate) const MINT_PATH: &str = "/public/nshm/common_activity_auth/web/login/account";
const LOGOUT_PATH: &str = "/public/nshm/common_activity_auth/logout/account";
const ORIGIN: &str = "https://www.swordofjustice.com";
const ACCEPT: &str = "application/json, text/javascript, */*; q=0.01";

/// 網站回傳的 code 與訊息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerReply {
    /// code；非整數時為 `None`。
    pub code: Option<i64>,
    /// 訊息。
    pub message: Option<String>,
}

impl ServerReply {
    /// code 為 0。
    pub fn is_ok(&self) -> bool {
        self.code == Some(0)
    }
}

/// 選用查詢的結果：資料，或網站明確拒絕時的 code 與訊息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup {
    /// code 為 0 時的 `data` 物件。
    Data(Map<String, Value>),
    /// 網站以非 0 的 code 拒絕。
    Refused(ServerReply),
}

/// 活動 API 用戶端；網路與時間來源可替換。
#[derive(Debug, Clone)]
pub struct Client {
    http: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
}

impl Client {
    /// 以指定的傳輸層與時鐘建立用戶端。
    pub fn new(http: Arc<dyn Transport>, clock: Arc<dyn Clock>) -> Self {
        Self { http, clock }
    }

    /// 正式環境用戶端：ureq 與系統時鐘。
    pub fn live() -> Self {
        Self::new(Arc::new(UreqTransport::new()), Arc::new(SystemClock))
    }

    /// 目前台北時間。
    pub fn now(&self) -> DateTime<FixedOffset> {
        self.clock.now()
    }

    fn headers(site: Site, account_token: Option<&str>) -> Vec<(String, String)> {
        let mut headers = vec![
            ("Origin".to_owned(), ORIGIN.to_owned()),
            ("Referer".to_owned(), site.page().to_owned()),
            ("Accept".to_owned(), "application/json".to_owned()),
        ];
        if let Some(token) = account_token {
            headers.push(("Cookie".to_owned(), format!("{ACCOUNT_COOKIE}={token}")));
        }
        headers.extend(
            site.extra_headers()
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        );
        headers
    }

    /// 單次活動 API 請求並解析 JSON；只送一次，連線、狀態碼或 JSON 有問題即停止。
    fn exchange(
        &self,
        site: Site,
        session: &Session,
        method: Method,
        path: &str,
        payload: Option<&Value>,
    ) -> Result<Value> {
        site.require_active(self.now())?;
        let base = if path == LOGIN_INFO_PATH {
            API
        } else {
            site.api_base()
        };
        let request = Request {
            method,
            url: format!("{base}{path}"),
            query: Vec::new(),
            headers: Self::headers(site, Some(&session.account_token)),
            body: payload.map(Value::to_string),
        };
        let failed = |reason: String| Error::Request {
            method: method.as_str(),
            path: path.to_owned(),
            reason,
            unconfirmed: method == Method::Post,
        };
        let response = self
            .http
            .send(&request)
            .map_err(|error| failed(error.to_string()))?;
        if response.status != 200 {
            return Err(failed(format!("HTTP {}", response.status)));
        }
        serde_json::from_str(&response.body).map_err(|_| failed("ValueError".to_owned()))
    }

    /// 單次活動 API 請求；只送一次，網站拒絕或格式改變即停止。
    fn activity(
        &self,
        site: Site,
        session: &Session,
        method: Method,
        path: &str,
        payload: Option<&Value>,
    ) -> Result<Map<String, Value>> {
        let body = self.exchange(site, session, method, path, payload)?;
        let code = body.get("code");
        if code.and_then(Value::as_i64) != Some(0) || code.is_some_and(Value::is_boolean) {
            let shown = code.map_or_else(|| "?".to_owned(), Value::to_string);
            return Err(Error::Rejected {
                path: path.to_owned(),
                code: shown,
            });
        }
        match body.get("data") {
            Some(Value::Object(data)) => Ok(data.clone()),
            _ if method == Method::Post => Ok(Map::new()),
            _ => Err(Error::stop(format!("{path} 回應格式改變，停止操作"))),
        }
    }

    /// 唯讀查詢；回傳 `data` 物件。
    ///
    /// # Errors
    ///
    /// 活動已過期、連線失敗、網站拒絕或 `data` 不是物件時回傳錯誤。
    pub fn get(&self, site: Site, session: &Session, path: &str) -> Result<Map<String, Value>> {
        self.activity(site, session, Method::Get, path, None)
    }

    /// 唯讀查詢；網站以非 0 的 code 拒絕時回傳其 code 與訊息，由呼叫端決定是否算錯誤。
    ///
    /// # Errors
    ///
    /// 活動已過期、連線失敗、缺少 code 或 `data` 不是物件時回傳錯誤。
    pub(crate) fn lookup(&self, site: Site, session: &Session, path: &str) -> Result<Lookup> {
        let body = self.exchange(site, session, Method::Get, path, None)?;
        let changed = || Error::stop(format!("{path} 回應格式改變，停止操作"));
        let code = body
            .get("code")
            .and_then(Value::as_i64)
            .ok_or_else(changed)?;
        if code != 0 {
            return Ok(Lookup::Refused(ServerReply {
                code: Some(code),
                message: body
                    .get("message")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            }));
        }
        match body.get("data") {
            Some(Value::Object(data)) => Ok(Lookup::Data(data.clone())),
            _ => Err(changed()),
        }
    }

    /// 寫入請求；只送一次，失敗時標記為結果未確認。
    ///
    /// # Errors
    ///
    /// 活動已過期、連線失敗（結果未確認）或網站拒絕時回傳錯誤。
    pub fn post(
        &self,
        site: Site,
        session: &Session,
        path: &str,
        payload: Option<&Value>,
    ) -> Result<Map<String, Value>> {
        self.activity(site, session, Method::Post, path, payload)
    }

    /// 共用帳號資訊，用來核對 aid、角色、伺服器與活動。
    ///
    /// # Errors
    ///
    /// 同 [`Client::get`]。
    pub fn login_info(&self, site: Site, session: &Session) -> Result<Map<String, Value>> {
        self.get(site, session, LOGIN_INFO_PATH)
    }

    /// 從唯讀的帳號資訊讀出伺服器名稱；伺服器 ID 與 session 不符或查詢失敗時回傳 `None`。
    pub fn server_name(&self, site: Site, session: &Session) -> Option<String> {
        let info = self.login_info(site, session).ok()?;
        let extra = info.get("channelExtra")?;
        if id_text(extra.get("serverId")) != session.server_id {
            return None;
        }
        extra.get("serverName")?.as_str().map(str::to_owned)
    }

    /// 以 roleInfoToken 為活動簽發 account token，並建立新的 session。
    ///
    /// # Errors
    ///
    /// 活動未開放、連線失敗或網站未發出 token 時回傳錯誤。
    pub fn build_session(
        &self,
        site: Site,
        role_info_token: &str,
        role_cookie: Option<&str>,
    ) -> Result<Session> {
        let now = self.now();
        site.require_active(now)?;
        let request = Request {
            method: Method::Get,
            url: format!("{API}{MINT_PATH}"),
            query: vec![
                ("channel".to_owned(), "unisdk".to_owned()),
                ("activityName".to_owned(), site.activity().to_owned()),
                ("roleInfoToken".to_owned(), role_info_token.to_owned()),
            ],
            headers: vec![
                ("Origin".to_owned(), ORIGIN.to_owned()),
                ("Referer".to_owned(), site.page().to_owned()),
                ("Accept".to_owned(), ACCEPT.to_owned()),
            ],
            body: None,
        };
        let response = self.http.send(&request).map_err(|error| Error::Request {
            method: "GET",
            path: MINT_PATH.to_owned(),
            reason: error.to_string(),
            unconfirmed: false,
        })?;
        let body: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
        let reply = reply_of(&body, &response.body);
        let account_token = response.set_cookies.iter().find_map(|cookie| {
            let value = cookie.split_once(&format!("{ACCOUNT_COOKIE}="))?.1;
            Some(value.split(';').next().unwrap_or_default().to_owned())
        });
        let account_token = match account_token {
            Some(token) if reply.is_ok() && !token.is_empty() => token,
            _ => {
                return Err(Error::stop(format!(
                    "簽發失敗：code={} message={}",
                    reply
                        .code
                        .map_or_else(|| "?".to_owned(), |code| code.to_string()),
                    reply.message.unwrap_or_default()
                )));
            }
        };
        let data = body
            .get("data")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let extra = data
            .get("channelExtra")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Ok(Session {
            site: site.key().to_owned(),
            label: site.label().to_owned(),
            page: site.page().to_owned(),
            activity: site.activity().to_owned(),
            api_base: site.api_base().to_owned(),
            probe: site.probe().to_owned(),
            headers: site
                .extra_headers()
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            account_token,
            role_info_token: Some(role_info_token.to_owned()),
            role_cookie: role_cookie.map(str::to_owned),
            aid: id_text(data.get("aid")),
            username: data
                .get("username")
                .and_then(Value::as_str)
                .map(str::to_owned),
            role_id: id_text(extra.get("roleId")),
            server_id: id_text(extra.get("serverId")),
            role_name: extra
                .get("roleName")
                .and_then(Value::as_str)
                .map(str::to_owned),
            server_name: extra
                .get("serverName")
                .and_then(Value::as_str)
                .map(str::to_owned),
            captured_at: Some(now.format("%Y-%m-%dT%H:%M:%S").to_string()),
            role_info_exp: token::expires_at(role_info_token),
            extra: Map::new(),
        })
    }

    /// 呼叫網站登出 API，只撤銷 account token；roleInfoToken 不受影響。
    ///
    /// # Errors
    ///
    /// 連線失敗時回傳錯誤。
    pub fn logout(&self, site: Site, account_token: &str) -> Result<ServerReply> {
        let request = Request {
            method: Method::Get,
            url: format!("{API}{LOGOUT_PATH}"),
            query: Vec::new(),
            headers: Self::headers(site, Some(account_token)),
            body: None,
        };
        let response = self.http.send(&request).map_err(|error| Error::Request {
            method: "GET",
            path: LOGOUT_PATH.to_owned(),
            reason: error.to_string(),
            unconfirmed: true,
        })?;
        let body: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
        Ok(reply_of(&body, &response.body))
    }

    /// 以唯讀路徑檢查 session 是否仍有效。
    ///
    /// # Errors
    ///
    /// 活動已過期或連線失敗時回傳錯誤；網站拒絕以 [`ServerReply`] 回傳。
    pub fn probe(&self, site: Site, session: &Session) -> Result<ServerReply> {
        site.require_active(self.now())?;
        let request = Request {
            method: Method::Get,
            url: format!("{}{}", site.api_base(), site.probe()),
            query: Vec::new(),
            headers: Self::headers(site, Some(&session.account_token)),
            body: None,
        };
        let response = self.http.send(&request).map_err(|error| Error::Request {
            method: "GET",
            path: site.probe().to_owned(),
            reason: error.to_string(),
            unconfirmed: false,
        })?;
        let body: Value = serde_json::from_str(&response.body).unwrap_or(Value::Null);
        Ok(reply_of(&body, &response.body))
    }
}

fn reply_of(body: &Value, raw: &str) -> ServerReply {
    match body {
        Value::Object(map) => ServerReply {
            code: map.get("code").and_then(Value::as_i64),
            message: map
                .get("message")
                .and_then(Value::as_str)
                .map(str::to_owned),
        },
        _ => ServerReply {
            code: Some(-1),
            message: Some(raw.chars().take(200).collect()),
        },
    }
}

/// 將字串或數字 ID 轉為文字，與網站回傳的型別無關。
pub(crate) fn id_text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::http::Response;
    use crate::testing::{MockTransport, TestClock};

    fn client(transport: MockTransport) -> (Client, Arc<MockTransport>) {
        let transport = Arc::new(transport);
        let client = Client::new(
            transport.clone(),
            Arc::new(TestClock::at("2026-12-10T12:00:00+08:00")),
        );
        (client, transport)
    }

    #[test]
    fn post_failure_is_marked_unconfirmed_and_not_retried() {
        let (client, transport) = client(MockTransport::new(|_| {
            Err(crate::HttpError {
                timeout: true,
                message: "timeout".to_owned(),
            })
        }));
        let session = Session::for_test(Site::Vip);
        let error = client
            .post(Site::Vip, &session, "/checkin/do", None)
            .expect_err("timeout must fail");
        assert!(error.to_string().contains("勿直接重送"), "{error}");
        assert_eq!(transport.calls().len(), 1);
    }

    #[test]
    fn rejected_code_and_non_object_data_stop() {
        let (client, _) = client(MockTransport::new(|request| {
            if request.url.ends_with("/a") {
                Ok(Response {
                    status: 200,
                    set_cookies: vec![],
                    body: json!({"code": 20000}).to_string(),
                })
            } else {
                MockTransport::ok_json(json!([1]))
            }
        }));
        let session = Session::for_test(Site::Vip);
        assert!(matches!(
            client.get(Site::Vip, &session, "/a"),
            Err(Error::Rejected { .. })
        ));
        assert!(matches!(
            client.get(Site::Vip, &session, "/b"),
            Err(Error::Stop(_))
        ));
    }

    #[test]
    fn lookup_reports_a_refusal_with_its_message_and_stops_on_malformed_bodies() {
        let (client, mock) = client(MockTransport::new(|request| {
            let body = if request.url.ends_with("/refused") {
                json!({"code": 30001, "message": "活動未開放", "data": null})
            } else if request.url.ends_with("/no-code") {
                json!({"data": {}})
            } else if request.url.ends_with("/list") {
                json!({"code": 0, "data": [1]})
            } else {
                json!({"code": 0, "data": {"a": 1}})
            };
            Ok(Response {
                status: 200,
                set_cookies: vec![],
                body: body.to_string(),
            })
        }));
        let session = Session::for_test(Site::Vip);
        assert_eq!(
            client
                .lookup(Site::Vip, &session, "/refused")
                .expect("網站拒絕不是錯誤"),
            Lookup::Refused(ServerReply {
                code: Some(30001),
                message: Some("活動未開放".to_owned())
            })
        );
        assert!(matches!(
            client.lookup(Site::Vip, &session, "/no-code"),
            Err(Error::Stop(_))
        ));
        assert!(matches!(
            client.lookup(Site::Vip, &session, "/list"),
            Err(Error::Stop(_))
        ));
        let Lookup::Data(data) = client.lookup(Site::Vip, &session, "/ok").expect("成功") else {
            panic!("code 為 0 應回傳資料");
        };
        assert_eq!(data["a"], 1);
        assert!(mock.calls().iter().all(|call| call.method == Method::Get));
    }

    #[test]
    fn build_session_reads_token_from_set_cookie() {
        let (client, transport) = client(MockTransport::new(|_| {
            Ok(Response {
                status: 200,
                set_cookies: vec![format!("{ACCOUNT_COOKIE}=fresh-token; Path=/; HttpOnly")],
                body: json!({"code": 0, "data": {"aid": 77, "channelExtra": {"roleId": "r1", "serverId": 9, "serverName": "緣定今生"}}}).to_string(),
            })
        }));
        let session = client
            .build_session(Site::Official, "a.b.c", None)
            .expect("mint succeeds");
        assert_eq!(session.account_token, "fresh-token");
        assert_eq!(session.aid.as_deref(), Some("77"));
        assert_eq!(session.server_id.as_deref(), Some("9"));
        assert_eq!(session.server_name.as_deref(), Some("緣定今生"));
        let call = &transport.calls()[0];
        assert!(call.query.contains(&(
            "activityName".to_owned(),
            Site::Official.activity().to_owned()
        )));
    }

    #[test]
    fn server_name_requires_matching_server_id() {
        let reply = |server: u32| {
            MockTransport::new(move |_| {
                Ok(Response {
                    status: 200,
                    set_cookies: Vec::new(),
                    body: json!({"code": 0, "data": {"channelExtra": {"serverId": server, "serverName": "緣定今生"}}}).to_string(),
                })
            })
        };
        let mut session = Session::for_test(Site::Vip);
        session.server_id = Some("2103".to_owned());
        let (matching, _) = client(reply(2103));
        assert_eq!(
            matching.server_name(Site::Vip, &session).as_deref(),
            Some("緣定今生")
        );
        let (other, _) = client(reply(9));
        assert_eq!(other.server_name(Site::Vip, &session), None);
    }

    #[test]
    fn official_requests_carry_area_header() {
        let headers = Client::headers(Site::Official, Some("t"));
        assert!(headers.contains(&("area".to_owned(), "hmt".to_owned())));
    }
}
