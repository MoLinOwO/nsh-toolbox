//! HTTP 傳輸層；正式環境使用 ureq，測試使用腳本化回應。

use std::fmt;
use std::io::Read;
use std::time::Duration;

/// HTTP 方法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// GET。
    Get,
    /// POST（JSON body）。
    Post,
}

impl Method {
    /// 大寫方法名稱。
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
        }
    }
}

/// 一次 HTTP 請求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// 方法。
    pub method: Method,
    /// 完整網址（可含 query）。
    pub url: String,
    /// 額外的 query 參數，會經過編碼。
    pub query: Vec<(String, String)>,
    /// header。
    pub headers: Vec<(String, String)>,
    /// JSON body。
    pub body: Option<String>,
}

/// HTTP 回應。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
    /// 狀態碼。
    pub status: u16,
    /// 所有 Set-Cookie header。
    pub set_cookies: Vec<String>,
    /// 回應內容。
    pub body: String,
}

/// 傳輸失敗（逾時或連線問題），伺服器是否收到請求未知。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpError {
    /// 是否為逾時。
    pub timeout: bool,
    /// 說明。
    pub message: String,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.timeout {
            f.write_str("Timeout")
        } else {
            f.write_str(&self.message)
        }
    }
}

impl std::error::Error for HttpError {}

/// 送出 HTTP 請求的方式。
pub trait Transport: Send + Sync + fmt::Debug {
    /// 送出一次請求，不重試、不跟隨重導向。
    ///
    /// # Errors
    ///
    /// 連線失敗或逾時時回傳 [`HttpError`]；非 2xx 狀態碼仍以 [`Response`] 回傳。
    fn send(&self, request: &Request) -> Result<Response, HttpError>;
}

/// 以 ureq 實作的傳輸層，逾時 20 秒、不跟隨重導向。
#[derive(Debug, Clone)]
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl UreqTransport {
    /// 建立正式環境使用的傳輸層。
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(20)))
            .max_redirects(0)
            .http_status_as_error(false)
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

fn to_http_error(error: ureq::Error) -> HttpError {
    HttpError {
        timeout: matches!(error, ureq::Error::Timeout(_)),
        message: error.to_string(),
    }
}

impl Transport for UreqTransport {
    fn send(&self, request: &Request) -> Result<Response, HttpError> {
        let result = match request.method {
            Method::Get => {
                let mut builder = self.agent.get(&request.url);
                for (key, value) in &request.query {
                    builder = builder.query(key, value);
                }
                for (key, value) in &request.headers {
                    builder = builder.header(key, value);
                }
                builder.call()
            }
            Method::Post => {
                let mut builder = self
                    .agent
                    .post(&request.url)
                    .header("Content-Type", "application/json");
                for (key, value) in &request.query {
                    builder = builder.query(key, value);
                }
                for (key, value) in &request.headers {
                    builder = builder.header(key, value);
                }
                match &request.body {
                    Some(body) => builder.send(body.as_bytes()),
                    None => builder.send_empty(),
                }
            }
        };
        let mut response = result.map_err(to_http_error)?;
        let set_cookies = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|value| value.to_str().ok())
            .map(str::to_owned)
            .collect();
        let mut body = String::new();
        response
            .body_mut()
            .as_reader()
            .read_to_string(&mut body)
            .map_err(|error| HttpError {
                timeout: false,
                message: error.to_string(),
            })?;
        Ok(Response {
            status: response.status().as_u16(),
            set_cookies,
            body,
        })
    }
}

#[cfg(test)]
pub(crate) use mock::MockTransport;

#[cfg(test)]
mod mock {
    use std::fmt;
    use std::sync::Mutex;

    use super::{HttpError, Request, Response, Transport};

    type Handler = dyn Fn(&Request) -> Result<Response, HttpError> + Send + Sync;

    /// 依請求內容回應並記錄所有請求的測試傳輸層。
    pub(crate) struct MockTransport {
        handler: Box<Handler>,
        calls: Mutex<Vec<Request>>,
    }

    impl fmt::Debug for MockTransport {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("MockTransport").finish_non_exhaustive()
        }
    }

    impl MockTransport {
        pub(crate) fn new(
            handler: impl Fn(&Request) -> Result<Response, HttpError> + Send + Sync + 'static,
        ) -> Self {
            Self {
                handler: Box::new(handler),
                calls: Mutex::new(Vec::new()),
            }
        }

        /// 以 `{"code":0,"data":...}` 回應的便利函式。
        pub(crate) fn ok_json(data: serde_json::Value) -> Result<Response, HttpError> {
            Ok(Response {
                status: 200,
                set_cookies: Vec::new(),
                body: serde_json::json!({"code": 0, "message": "成功", "data": data}).to_string(),
            })
        }

        pub(crate) fn calls(&self) -> Vec<Request> {
            self.calls.lock().expect("mock calls lock").clone()
        }
    }

    impl Transport for MockTransport {
        fn send(&self, request: &Request) -> Result<Response, HttpError> {
            self.calls
                .lock()
                .expect("mock calls lock")
                .push(request.clone());
            (self.handler)(request)
        }
    }
}
