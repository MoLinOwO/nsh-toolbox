//! 工具共用的錯誤型別。

/// 核心流程的錯誤；任何寫入前後無法確認的狀態都以錯誤中止，不重送。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 安全停止：格式改變、身份不符、期限已過或結果未確認。
    #[error("{0}")]
    Stop(String),
    /// HTTP 請求本身失敗（逾時、連線中斷、非 200）。
    #[error("{method} {path} 請求失敗（{reason}）{}", if *.unconfirmed { "；操作結果未確認，先查狀態，勿直接重送" } else { "" })]
    Request {
        /// HTTP 方法。
        method: &'static str,
        /// 請求路徑。
        path: String,
        /// 失敗原因。
        reason: String,
        /// 寫入請求可能已送達伺服器。
        unconfirmed: bool,
    },
    /// 網站回應非 0 的 code，通常代表登入失效或需要手動驗證。
    #[error("{path} 被網站拒絕，code={code}；請檢查登入或手動驗證")]
    Rejected {
        /// 請求路徑。
        path: String,
        /// 網站回傳的 code。
        code: String,
    },
    /// 角色憑證不存在或已過期，需要使用者重新手動綁定。
    #[error("{0}")]
    NeedsBinding(String),
    /// 讀寫 session 檔失敗。
    #[error("讀寫 session 檔失敗：{0}")]
    Io(#[from] std::io::Error),
    /// 瀏覽器遠端偵錯（CDP）連線或指令失敗。
    #[error("瀏覽器連線失敗：{0}")]
    Browser(String),
}

impl Error {
    /// 建立安全停止錯誤。
    pub fn stop(message: impl Into<String>) -> Self {
        Self::Stop(message.into())
    }
}

/// 核心流程的結果型別。
pub type Result<T> = std::result::Result<T, Error>;
