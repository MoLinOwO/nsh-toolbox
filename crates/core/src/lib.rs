//! 逆水寒丨工具箱的核心邏輯：台服官網登入 session、簽到、領獎、每日抽獎與 Discord 簽到。
//!
//! 網路與時間都經由 [`Transport`] 與 [`Clock`] 注入，指令列與桌面程式共用同一套流程。

mod api;
pub mod benefits;
mod bind;
pub mod browser;
mod clock;
pub mod daily;
pub mod discord;
mod error;
mod http;
pub mod lottery;
pub mod member;
mod site;
mod store;
mod token;

pub use api::{ACCOUNT_COOKIE, Client, LOGIN_INFO_PATH, ROLE_COOKIE, ServerReply};
pub use bind::bind_with_new_browser;
pub use clock::{Clock, SystemClock, parse_time, taipei};
pub use error::{Error, Result};
pub use http::{HttpError, Method, Request, Response, Transport, UreqTransport};
pub use site::{API, Site, WindowState};
pub use store::{Session, Store, default_browser_dir, default_browser_profile, default_store_path};
pub use token::{expires_at, is_expired, mask, payload};

#[cfg(test)]
pub(crate) mod testing {
    //! 測試用的固定時鐘與腳本化網路回應。
    pub(crate) use crate::clock::TestClock;
    pub(crate) use crate::http::MockTransport;
}
