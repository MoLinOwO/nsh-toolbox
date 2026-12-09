//! session 檔（sessions.json）的讀寫，與 Python 版格式相容。

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::site::Site;
use crate::token;

/// 單一活動的已登入 session。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    /// 站點名稱。
    #[serde(default)]
    pub site: String,
    /// 顯示名稱。
    #[serde(default)]
    pub label: String,
    /// 活動頁網址。
    #[serde(default)]
    pub page: String,
    /// activityName。
    #[serde(default)]
    pub activity: String,
    /// API 根路徑。
    #[serde(default)]
    pub api_base: String,
    /// 檢查用路徑。
    #[serde(default)]
    pub probe: String,
    /// 額外 header。
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// 活動 account token。
    #[serde(default)]
    pub account_token: String,
    /// 可重新簽發 account token 的角色憑證。
    #[serde(default)]
    pub role_info_token: Option<String>,
    /// 角色 cookie。
    #[serde(default)]
    pub role_cookie: Option<String>,
    /// 帳號 ID。
    #[serde(default, deserialize_with = "id")]
    pub aid: Option<String>,
    /// 帳號名稱。
    #[serde(default)]
    pub username: Option<String>,
    /// 角色 ID。
    #[serde(default, deserialize_with = "id")]
    pub role_id: Option<String>,
    /// 伺服器 ID。
    #[serde(default, deserialize_with = "id")]
    pub server_id: Option<String>,
    /// 角色名稱。
    #[serde(default)]
    pub role_name: Option<String>,
    /// 伺服器名稱（例如「緣定今生」）。舊版沒有保存，每日流程會補上。
    #[serde(default)]
    pub server_name: Option<String>,
    /// 擷取或簽發時間。
    #[serde(default)]
    pub captured_at: Option<String>,
    /// roleInfoToken 的 exp。
    #[serde(default)]
    pub role_info_exp: Option<i64>,
    /// 未知欄位原樣保留。
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn id<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<String>, D::Error> {
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(crate::api::id_text(value.as_ref()))
}

impl Session {
    /// aid、角色、伺服器三元組，用來確認多站點是同一個角色。
    pub fn identity(&self) -> (Option<&str>, Option<&str>, Option<&str>) {
        (
            self.aid.as_deref(),
            self.role_id.as_deref(),
            self.server_id.as_deref(),
        )
    }

    /// roleInfoToken 仍未過期。
    pub fn has_live_role_token(&self, now: DateTime<FixedOffset>) -> bool {
        self.role_info_token
            .as_deref()
            .is_some_and(|token| !token::is_expired(token, now))
    }

    #[cfg(test)]
    pub(crate) fn for_test(site: Site) -> Self {
        Self {
            site: site.key().to_owned(),
            label: site.label().to_owned(),
            page: site.page().to_owned(),
            activity: site.activity().to_owned(),
            api_base: site.api_base().to_owned(),
            probe: site.probe().to_owned(),
            headers: BTreeMap::new(),
            account_token: "fake-account-token".to_owned(),
            role_info_token: None,
            role_cookie: None,
            aid: Some("fake-aid".to_owned()),
            username: None,
            role_id: Some("fake-role".to_owned()),
            server_id: Some("fake-server".to_owned()),
            role_name: None,
            server_name: None,
            captured_at: None,
            role_info_exp: None,
            extra: Map::new(),
        }
    }
}

/// session 檔內容；未知站點的資料原樣保留，避免覆寫時遺失。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Store {
    sessions: BTreeMap<Site, Session>,
    other: Map<String, Value>,
}

impl Store {
    /// 讀取 session 檔；檔案不存在時回傳空的 store。
    ///
    /// # Errors
    ///
    /// 檔案無法讀取或不是有效的 JSON 物件時回傳錯誤，避免之後覆寫掉原資料。
    pub fn load(path: &Path) -> Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(error.into()),
        };
        let root: Map<String, Value> = serde_json::from_str(&text).map_err(|error| {
            Error::stop(format!("{} 不是有效的 session 檔：{error}", path.display()))
        })?;
        let mut store = Self::default();
        for (key, value) in root {
            match key.parse::<Site>() {
                Ok(site) => {
                    let session = serde_json::from_value(value)
                        .map_err(|error| Error::stop(format!("{key} session 格式錯誤：{error}")))?;
                    store.sessions.insert(site, session);
                }
                Err(_) => {
                    store.other.insert(key, value);
                }
            }
        }
        Ok(store)
    }

    /// 寫入 session 檔，僅限目前使用者讀寫。
    ///
    /// # Errors
    ///
    /// 目錄建立或寫入失敗時回傳錯誤；原檔案在新內容完整寫入前不會被取代。
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut root = self.other.clone();
        for (site, session) in &self.sessions {
            root.insert(
                site.key().to_owned(),
                serde_json::to_value(session).map_err(|e| Error::stop(e.to_string()))?,
            );
        }
        let text = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|e| Error::stop(e.to_string()))?;
        if let Some(parent) = path.parent() {
            create_private_dir(parent)?;
        }
        let temp = path.with_extension("json.tmp");
        {
            let mut file = private_file(&temp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(&temp, path)?;
        restrict_to_owner(path);
        Ok(())
    }

    /// 指定站點的 session。
    pub fn get(&self, site: Site) -> Option<&Session> {
        self.sessions.get(&site)
    }

    /// 新增或取代 session。
    pub fn insert(&mut self, site: Site, session: Session) {
        self.sessions.insert(site, session);
    }

    /// 依站點順序列出 session。
    pub fn iter(&self) -> impl Iterator<Item = (Site, &Session)> {
        self.sessions.iter().map(|(site, session)| (*site, session))
    }

    /// 沒有任何 session。
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    /// 選擇用來重新簽發的 roleInfoToken 來源：優先使用指定站點，其次任一未過期者。
    pub fn role_source(
        &self,
        preferred: Option<Site>,
        now: DateTime<FixedOffset>,
    ) -> Option<(Site, &Session)> {
        let candidates: Vec<(Site, &Session)> = self
            .iter()
            .filter(|(_, session)| session.role_info_token.is_some())
            .collect();
        let alive: Vec<(Site, &Session)> = candidates
            .iter()
            .copied()
            .filter(|(_, session)| session.has_live_role_token(now))
            .collect();
        let pool = if alive.is_empty() { candidates } else { alive };
        preferred
            .and_then(|site| {
                pool.iter()
                    .copied()
                    .find(|(candidate, _)| *candidate == site)
            })
            .or_else(|| pool.first().copied())
    }
}

fn create_private_dir(path: &Path) -> Result<()> {
    if path.as_os_str().is_empty() || path.exists() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(path)?;
    Ok(())
}

fn private_file(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

#[cfg(unix)]
fn restrict_to_owner(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    // ponytail: 權限設定失敗不阻擋儲存；檔案仍在使用者自己的目錄內。
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(windows)]
fn restrict_to_owner(path: &Path) {
    use std::process::{Command, Stdio};
    // 必須帶完整網域（DOMAIN\user），否則 icacls 會截斷名稱，連本人也讀不到。
    let account = format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap_or_default(),
        std::env::var("USERNAME").unwrap_or_default()
    );
    let _ = Command::new("icacls")
        .arg(path)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{account}:F"))
        .args(["SYSTEM:F", "Administrators:F"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(any(unix, windows)))]
fn restrict_to_owner(_path: &Path) {}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

fn home_dir() -> PathBuf {
    env_dir(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .unwrap_or_else(|| PathBuf::from("."))
}

fn local_data_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").unwrap_or_else(|| home_dir().join("AppData").join("Local"))
}

/// 預設 session 檔位置。
///
/// Windows 為 `%LOCALAPPDATA%\sword-session\sessions.json`；其他系統為
/// `${XDG_STATE_HOME:-~/.local/state}/sword-session/sessions.json`。
pub fn default_store_path() -> PathBuf {
    if cfg!(windows) {
        local_data_dir().join("sword-session").join("sessions.json")
    } else {
        env_dir("XDG_STATE_HOME")
            .unwrap_or_else(|| home_dir().join(".local").join("state"))
            .join("sword-session")
            .join("sessions.json")
    }
}

/// 預設的瀏覽器使用者資料目錄（Edge）。
pub fn default_browser_dir() -> PathBuf {
    if cfg!(windows) {
        local_data_dir()
            .join("Microsoft")
            .join("Edge")
            .join("User Data")
    } else {
        env_dir("XDG_CONFIG_HOME")
            .unwrap_or_else(|| home_dir().join(".config"))
            .join("microsoft-edge")
    }
}

/// 一鍵綁定使用的專用瀏覽器資料目錄，桌面程式與指令列共用。
///
/// Windows 為 `%LOCALAPPDATA%\nsh-benefits\browser-profile`；其他系統為
/// `${XDG_STATE_HOME:-~/.local/state}/nsh-benefits/browser-profile`。
pub fn default_browser_profile() -> PathBuf {
    let base = if cfg!(windows) {
        local_data_dir()
    } else {
        env_dir("XDG_STATE_HOME").unwrap_or_else(|| home_dir().join(".local").join("state"))
    };
    base.join("nsh-benefits").join("browser-profile")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::fixed;

    #[test]
    fn python_store_round_trips_and_keeps_unknown_entries() {
        let dir = std::env::temp_dir().join(format!("nsh-store-test-{}", std::process::id()));
        let path = dir.join("sessions.json");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let python = r#"{
          "vip": {"site": "vip", "account_token": "t", "aid": 123, "role_id": "r", "server_id": 5,
                  "role_info_token": null, "role_cookie": null, "headers": {}, "future_field": true},
          "someday": {"keep": 1}
        }"#;
        fs::write(&path, python).expect("write python store");
        let store = Store::load(&path).expect("load python store");
        let vip = store.get(Site::Vip).expect("vip session");
        assert_eq!(vip.identity(), (Some("123"), Some("r"), Some("5")));
        store.save(&path).expect("save");
        let again = Store::load(&path).expect("reload");
        assert_eq!(again, store);
        let raw: Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
        assert_eq!(raw["someday"]["keep"], 1);
        assert_eq!(raw["vip"]["future_field"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_store_is_an_error_instead_of_empty() {
        let dir = std::env::temp_dir().join(format!("nsh-store-bad-{}", std::process::id()));
        let path = dir.join("sessions.json");
        fs::create_dir_all(&dir).expect("create temp dir");
        fs::write(&path, "not json").expect("write");
        assert!(Store::load(&path).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn role_source_prefers_requested_live_token() {
        use base64::Engine;
        let token = |exp: i64| {
            let body = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(format!(r#"{{"exp":{exp}}}"#));
            format!("h.{body}.s")
        };
        let now = fixed("2026-12-10T00:00:00+08:00");
        let mut store = Store::default();
        let mut vip = Session::for_test(Site::Vip);
        vip.role_info_token = Some(token(1));
        let mut official = Session::for_test(Site::Official);
        official.role_info_token = Some(token(4_000_000_000));
        store.insert(Site::Vip, vip);
        store.insert(Site::Official, official);
        assert_eq!(
            store
                .role_source(Some(Site::Vip), now)
                .map(|(site, _)| site),
            Some(Site::Official)
        );
        assert_eq!(
            store.role_source(None, now).map(|(site, _)| site),
            Some(Site::Official)
        );
    }
}
