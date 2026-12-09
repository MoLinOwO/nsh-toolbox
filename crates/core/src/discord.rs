//! Discord 每日簽到：在專用瀏覽器打開「小寒」機器人的簽到訊息，按一次「簽到」並確認回覆。
//!
//! 使用者需先用 [`login_with_new_browser`] 在專用瀏覽器登入 Discord；工具不讀取或保存 Discord 憑證。
//! 用程式操作 Discord 使用者帳號不符合 Discord 服務條款，可能導致帳號受限，由使用者自行決定是否啟用。

use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::bind::{close, launch_dedicated};
use crate::browser::{
    self, Cdp, POLL_INTERVAL, attach_page, browser_error, create_page, deadline_after, evaluate,
};
use crate::error::{Error, Result};

/// 簽到訊息（專線1）。
pub const CHECKIN_URL: &str =
    "https://discord.com/channels/1232177494984097812/1376479545426972733/1378718094813429902";
const MESSAGE_ID: &str = "1378718094813429902";
const LOGIN_URL: &str = "https://discord.com/login";
/// 等待 Discord 載入簽到訊息的上限。
const LOAD_WAIT: Duration = Duration::from_secs(90);
/// 按下簽到後等待機器人回覆的上限。
const REPLY_WAIT: Duration = Duration::from_secs(30);

/// 簽到結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckIn {
    /// 本次簽到成功。
    Success,
    /// 今天已經簽到過。
    AlreadyDone,
}

/// 頁面上機器人私人回覆的關鍵字出現次數。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
struct Replies {
    ok: u32,
    already: u32,
    cooldown: u32,
    timeout: u32,
}

/// 比對按下前後的回覆，判斷結果；還沒有新回覆時為 `None`。
fn classify(before: Replies, after: Replies) -> Option<Result<CheckIn>> {
    if after.ok > before.ok {
        Some(Ok(CheckIn::Success))
    } else if after.already > before.already {
        Some(Ok(CheckIn::AlreadyDone))
    } else if after.cooldown > before.cooldown {
        Some(Err(browser_error("機器人回覆按鈕冷卻中，稍後再試")))
    } else if after.timeout > before.timeout {
        Some(Err(browser_error("機器人未及時回應，稍後再試")))
    } else {
        None
    }
}

const BUTTON: &str = "(() => {
    const msg = document.querySelector('[id$=\"-MESSAGE\"]');
    const li = msg && (msg.closest('li') || msg);
    return li && [...li.querySelectorAll('button')]
        .find(b => ['簽到', '✅ 簽到'].includes((b.innerText || '').trim()));
})()";

fn state_script() -> String {
    format!(
        "(() => {{
            if (location.hostname !== 'discord.com') return 'loading';
            if (/^\\/(login|register)/.test(location.pathname)) return 'login';
            const button = {};
            if (!button) return 'loading';
            return button.disabled ? 'disabled' : 'ready';
        }})()",
        BUTTON.replace("MESSAGE", MESSAGE_ID)
    )
}

fn click_script() -> String {
    format!(
        "(() => {{
            const button = {};
            if (!button || button.disabled) return false;
            button.scrollIntoView({{block: 'center'}});
            button.click();
            return true;
        }})()",
        BUTTON.replace("MESSAGE", MESSAGE_ID)
    )
}

// 頻道只有機器人的固定訊息，一般成員不能發言；新載入的頁面不含先前的私人回覆。
const REPLIES: &str = "(() => {
    const list = document.querySelector('[data-list-id=\"chat-messages\"]') || document.body;
    const text = list.innerText || '';
    const count = s => text.split(s).length - 1;
    return JSON.stringify({ok: count('簽到成功'), already: count('已經簽到'),
        cooldown: count('間隔為30秒'), timeout: count('未及時回應')});
})()";

fn replies(cdp: &mut Cdp, session: &str) -> Result<Replies> {
    let reply = evaluate(
        cdp,
        session,
        REPLIES,
        deadline_after(Duration::from_secs(10))?,
    )?;
    reply
        .as_ref()
        .and_then(Value::as_str)
        .and_then(|text| serde_json::from_str(text).ok())
        .ok_or_else(|| browser_error("無法讀取 Discord 頁面上的回覆"))
}

fn open_page(cdp: &mut Cdp, url: &str) -> Result<String> {
    let target = create_page(cdp)?;
    let session = attach_page(cdp, &target)?;
    for method in ["Page.enable", "Runtime.enable"] {
        cdp.send(method, json!({}), Some(&session))?;
    }
    let result = cdp.send("Page.navigate", json!({"url": url}), Some(&session))?;
    if result.get("errorText").is_some() {
        return Err(browser_error("瀏覽器無法載入 Discord"));
    }
    Ok(session)
}

/// 在已開啟的瀏覽器中完成一次簽到。
fn check_in(cdp: &mut Cdp, out: &mut dyn FnMut(&str)) -> Result<CheckIn> {
    let session = open_page(cdp, CHECKIN_URL)?;
    out("Discord：已開啟簽到訊息，等待載入");
    let state = state_script();
    let deadline = deadline_after(LOAD_WAIT)?;
    loop {
        let reply = evaluate(cdp, &session, &state, deadline)?;
        match reply.as_ref().and_then(Value::as_str) {
            Some("ready") => break,
            Some("login") => {
                return Err(Error::NeedsBinding(
                    "Discord 尚未登入，請按「登入 Discord」".to_owned(),
                ));
            }
            Some("disabled") => return Err(browser_error("簽到按鈕目前無法按，稍後再試")),
            _ => {}
        }
        if Instant::now() >= deadline {
            return Err(browser_error("等待 Discord 簽到訊息載入逾時"));
        }
        thread::sleep(POLL_INTERVAL * 4);
    }
    // 等介面接上事件處理後再按，避免按下沒有反應。
    thread::sleep(Duration::from_secs(2));
    let before = replies(cdp, &session)?;
    let clicked = evaluate(
        cdp,
        &session,
        &click_script(),
        deadline_after(Duration::from_secs(10))?,
    )?;
    if clicked != Some(Value::Bool(true)) {
        return Err(browser_error("找不到可按的簽到按鈕"));
    }
    out("Discord：已按下簽到，等待機器人回覆");
    // ponytail: 每次只按一次；沒看到回覆就當失敗，交給排程 30 分鐘後重試（重按只會得到「已經簽到」）。
    let deadline = deadline_after(REPLY_WAIT)?;
    while Instant::now() < deadline {
        thread::sleep(Duration::from_secs(1));
        if let Some(result) = classify(before, replies(cdp, &session)?) {
            return result;
        }
    }
    Err(browser_error("已按下簽到，但沒看到機器人回覆，結果未確認"))
}

/// 啟動專用瀏覽器執行一次 Discord 簽到，完成後關閉瀏覽器。
///
/// # Errors
///
/// 尚未登入 Discord 時回傳 [`Error::NeedsBinding`]；瀏覽器、頁面或回覆有問題時回傳錯誤。
pub fn check_in_with_new_browser(profile_dir: &Path, out: &mut dyn FnMut(&str)) -> Result<CheckIn> {
    let mut launched = launch_dedicated(profile_dir, "about:blank")?;
    let result = browser::connect(&launched.endpoint).and_then(|mut cdp| {
        let result = check_in(&mut cdp, out);
        let _ = cdp.send("Browser.close", json!({}), None);
        result
    });
    close(&mut launched.child);
    result
}

/// 啟動專用瀏覽器開啟 Discord 登入頁，等使用者手動登入（含驗證碼、2FA）後關閉。
///
/// # Errors
///
/// 等待逾時或瀏覽器操作失敗時回傳錯誤。
pub fn login_with_new_browser(
    profile_dir: &Path,
    wait: Duration,
    out: &mut dyn FnMut(&str),
) -> Result<()> {
    let mut launched = launch_dedicated(profile_dir, "about:blank")?;
    let result = browser::connect(&launched.endpoint).and_then(|mut cdp| {
        let session = open_page(&mut cdp, LOGIN_URL)?;
        out(&format!(
            "請在剛開啟的瀏覽器登入 Discord（最多等待 {} 分鐘）",
            wait.as_secs().div_ceil(60)
        ));
        let ready =
            "location.hostname === 'discord.com' && location.pathname.startsWith('/channels/')";
        let deadline = deadline_after(wait)?;
        let mut confirmed = 0;
        let result = loop {
            let reply = evaluate(&mut cdp, &session, ready, deadline)?;
            confirmed = if reply == Some(Value::Bool(true)) {
                confirmed + 1
            } else {
                0
            };
            // 連續兩次都在頻道頁才算登入完成，避免短暫轉址誤判。
            if confirmed >= 2 {
                break Ok(());
            }
            if Instant::now() >= deadline {
                break Err(Error::NeedsBinding("等待 Discord 登入逾時".to_owned()));
            }
            thread::sleep(Duration::from_secs(1));
        };
        let _ = cdp.send("Browser.close", json!({}), None);
        result
    });
    close(&mut launched.child);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(ok: u32, already: u32, cooldown: u32, timeout: u32) -> Replies {
        Replies {
            ok,
            already,
            cooldown,
            timeout,
        }
    }

    #[test]
    fn only_new_replies_decide_the_result() {
        let before = counts(0, 1, 0, 0);
        assert!(classify(before, before).is_none(), "沒有新回覆時繼續等");
        assert!(matches!(
            classify(before, counts(1, 1, 0, 0)),
            Some(Ok(CheckIn::Success))
        ));
        assert!(matches!(
            classify(before, counts(0, 2, 0, 0)),
            Some(Ok(CheckIn::AlreadyDone))
        ));
        assert!(matches!(classify(before, counts(0, 1, 1, 0)), Some(Err(_))));
        assert!(matches!(classify(before, counts(0, 1, 0, 1)), Some(Err(_))));
    }

    #[test]
    fn scripts_target_the_checkin_message() {
        for script in [state_script(), click_script()] {
            assert!(script.contains(MESSAGE_ID));
            assert!(!script.contains("-MESSAGE"));
        }
        assert!(CHECKIN_URL.ends_with(MESSAGE_ID));
    }
}
