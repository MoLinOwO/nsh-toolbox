//! 一鍵綁定：開啟專用瀏覽器，等待使用者手動登入綁定，再為所有開放中的活動簽發登入。

use std::net::TcpListener;
use std::path::Path;
use std::process::Child;
use std::time::Duration;

use serde_json::json;

use crate::api::Client;
use crate::browser::{self, BrowserKind};
use crate::error::{Error, Result};
use crate::site::{Site, WindowState};
use crate::store::Store;

/// 開啟專用瀏覽器（Edge 優先，其次 Chrome）完成綁定，並保存所有開放中活動的 session。
///
/// 驗證碼與角色綁定由使用者在瀏覽器內手動完成；工具只讀取綁定後的角色憑證。
/// 瀏覽器登入資料保存在 `profile_dir`，下次重新綁定時可沿用官網登入。
///
/// # Errors
///
/// 找不到瀏覽器、等待逾時、簽發失敗或存檔失敗時回傳錯誤。
pub fn bind_with_new_browser(
    client: &Client,
    store_path: &Path,
    profile_dir: &Path,
    wait: Duration,
    out: &mut dyn FnMut(&str),
) -> Result<()> {
    let mut launched = launch_dedicated(profile_dir, "about:blank")?;
    out(&format!(
        "請在剛開啟的瀏覽器中手動登入、完成驗證並綁定角色（最多等待 {} 分鐘）",
        wait.as_secs().div_ceil(60)
    ));
    let captured = (|| -> Result<Option<browser::Captured>> {
        let mut cdp = browser::connect(&launched.endpoint)?;
        let found = browser::capture(&mut cdp, Site::Vip, wait, out)?;
        // 關閉專用瀏覽器；登入資料留在專用目錄。
        let _ = cdp.send("Browser.close", json!({}), None);
        Ok(found)
    })();
    close(&mut launched.child);
    let found = captured?.ok_or_else(|| {
        Error::NeedsBinding("等待逾時，未取得角色憑證；請在瀏覽器完成綁定後再試一次".to_owned())
    })?;

    let now = client.now();
    let mut store = Store::load(store_path)?;
    for site in Site::ALL {
        if site.window_state(now) != WindowState::Active {
            continue;
        }
        let session =
            client.build_session(site, &found.role_info_token, found.role_cookie.as_deref())?;
        out(&format!("{}：已保存登入", site.label()));
        store.insert(site, session);
    }
    store.save(store_path)?;
    Ok(())
}

/// 以專用資料目錄啟動 Edge（沒有時用 Chrome），開在 `url`。
pub(crate) fn launch_dedicated(profile_dir: &Path, url: &str) -> Result<browser::Launched> {
    let (kind, executable) = [BrowserKind::Edge, BrowserKind::Chrome]
        .into_iter()
        .find_map(|kind| browser::find_browser(kind).map(|path| (kind, path)))
        .ok_or_else(|| {
            Error::Browser("找不到 Edge 或 Chrome，請先安裝其中一個瀏覽器".to_owned())
        })?;
    std::fs::create_dir_all(profile_dir)?;
    let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    browser::launch(kind, &executable, profile_dir, port, url)
}

/// 等候我們啟動的瀏覽器結束，最多 5 秒，否則強制結束。
pub(crate) fn close(child: &mut Child) {
    for _ in 0..50 {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
}
