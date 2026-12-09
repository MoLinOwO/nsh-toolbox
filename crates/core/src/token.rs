//! roleInfoToken（JWT）的讀取與遮罩顯示。

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, FixedOffset};
use serde_json::{Map, Value};

/// 讀取 JWT payload，不驗證簽章；格式錯誤時回傳 `None`。
pub fn payload(token: &str) -> Option<Map<String, Value>> {
    let raw = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(raw.trim_end_matches('=')).ok()?;
    match serde_json::from_slice(&bytes).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// JWT 的 exp（Unix 秒）。
pub fn expires_at(token: &str) -> Option<i64> {
    let exp = payload(token)?.get("exp")?.as_f64()?;
    Some(exp as i64)
}

/// 沒有 exp 或已過期都視為失效。
pub fn is_expired(token: &str, now: DateTime<FixedOffset>) -> bool {
    expires_at(token).is_none_or(|exp| now.timestamp() >= exp)
}

/// 只顯示憑證頭尾，供輸出與紀錄使用。
pub fn mask(value: &str) -> String {
    const KEEP: usize = 8;
    let chars: Vec<char> = value.chars().collect();
    if chars.is_empty() {
        return "(empty)".to_owned();
    }
    let head: String = chars.iter().take(KEEP).collect();
    if chars.len() <= KEEP * 2 {
        return format!("{head}...len{}", chars.len());
    }
    let tail: String = chars[chars.len() - KEEP..].iter().collect();
    format!("{head}...{tail} (len{})", chars.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::fixed;

    fn jwt(payload_json: &str) -> String {
        format!(
            "eyJhbGciOiJIUzI1NiJ9.{}.sig",
            URL_SAFE_NO_PAD.encode(payload_json)
        )
    }

    #[test]
    fn expiry_uses_exp_and_treats_missing_as_expired() {
        let token = jwt(r#"{"exp":1800000000,"roleId":"r"}"#);
        assert!(!is_expired(&token, fixed("2026-12-10T00:00:00+08:00")));
        assert!(is_expired(&token, fixed("2027-01-15T08:00:00Z")));
        assert!(is_expired(
            &jwt(r#"{"roleId":"r"}"#),
            fixed("2026-12-10T00:00:00+08:00")
        ));
        assert!(is_expired("not-a-jwt", fixed("2026-12-10T00:00:00+08:00")));
    }

    #[test]
    fn mask_never_reveals_the_middle() {
        let masked = mask("abcdefgh0123456789ABCDEFGH");
        assert_eq!(masked, "abcdefgh...ABCDEFGH (len26)");
        assert_eq!(mask(""), "(empty)");
    }
}
