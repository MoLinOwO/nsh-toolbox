//! 桌面程式的使用者資料、原子儲存與啟動設定。
use anyhow::{Context, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(crate) struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub log: PathBuf,
    pub lock: PathBuf,
    /// 綁定專用的瀏覽器資料目錄，保留官網登入以便下次重新綁定。
    pub profile: PathBuf,
}

fn env_path(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

#[cfg(target_os = "linux")]
fn xdg(key: &str, fallback: &str) -> Result<PathBuf> {
    env_path(key)
        .filter(|p| p.is_absolute())
        .or_else(|| env_path("HOME").map(|p| p.join(fallback)))
        .context("找不到使用者資料目錄")
}
impl Paths {
    pub fn discover() -> Result<Self> {
        #[cfg(windows)]
        let (config, state) = {
            let dir = env_path("LOCALAPPDATA").context("找不到 LOCALAPPDATA")?;
            (dir.clone(), dir)
        };
        #[cfg(target_os = "linux")]
        let (config, state) = (
            xdg("XDG_CONFIG_HOME", ".config")?,
            xdg("XDG_STATE_HOME", ".local/state")?,
        );
        let config = config.join("nsh-benefits");
        let state = state.join("nsh-benefits");
        fs::create_dir_all(&config)?;
        fs::create_dir_all(&state)?;
        Ok(Self {
            config: config.join("settings.json"),
            state: state.join("state.json"),
            log: state.join("daily.log"),
            lock: state.join("app.lock"),
            profile: state.join("browser-profile"),
        })
    }
    pub fn acquire(&self) -> Result<Option<fs::File>> {
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.lock)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
}
pub(crate) fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(data) => serde_json::from_slice(&data)
            .with_context(|| format!("{} 損壞，請修復後重新啟動", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e).with_context(|| format!("無法讀取 {}", path.display())),
    }
}
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("缺少父目錄")?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
pub(crate) fn save<T: Serialize + DeserializeOwned + Default>(path: &Path, data: &T) -> Result<()> {
    read::<T>(path)?;
    replace(path, &serde_json::to_vec_pretty(data)?)
}
const LIMIT: u64 = 512 * 1024;
pub(crate) fn append(path: &Path, line: &str) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if file.metadata()?.len() >= LIMIT {
        drop(file);
        fs::rename(path, path.with_extension("log.1"))?;
        file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
    }
    writeln!(file, "{line}")?;
    Ok(())
}
pub(crate) fn tail(path: &Path, limit: usize) -> Result<Vec<String>> {
    let data = match fs::read_to_string(path) {
        Ok(data) => data,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut lines: Vec<_> = data.lines().rev().take(limit).map(str::to_owned).collect();
    lines.reverse();
    Ok(lines)
}
#[cfg(windows)]
pub(crate) fn autostart(enable: bool) -> Result<()> {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Run")?;
    if enable {
        let exe = env::current_exe()?;
        key.set_value(
            "NshBenefits",
            &format!("\"{}\"", exe.to_str().context("執行路徑無法轉成文字")?),
        )?;
    } else if let Err(e) = key.delete_value("NshBenefits")
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e.into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
pub(crate) fn autostart(enable: bool) -> Result<()> {
    let dir = xdg("XDG_CONFIG_HOME", ".config")?.join("autostart");
    let path = dir.join("nsh-benefits.desktop");
    if enable {
        fs::create_dir_all(dir)?;
        let exe = env::current_exe()?;
        let exe = exe.to_str().context("執行路徑無法轉成文字")?;
        anyhow::ensure!(!exe.contains(['\n', '\r']), "執行路徑含有換行");
        let escaped = exe
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`")
            .replace('%', "%%")
            .replace('\\', "\\\\");
        replace(
            &path,
            format!("[Desktop Entry]\nType=Application\nName=逆水寒丨工具箱\nExec=\"{escaped}\"\n")
                .as_bytes(),
        )?;
    } else if let Err(e) = fs::remove_file(path)
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e.into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::Settings;
    #[test]
    fn invalid_configuration_is_preserved() {
        let dir = tempfile::tempdir().expect("暫存目錄");
        let path = dir.path().join("settings.json");
        let invalid = r#"{"time":"25:00","paused":false,"autostart":false}"#;
        fs::write(&path, invalid).expect("測試資料");
        assert!(save(&path, &Settings::default()).is_err());
        assert_eq!(fs::read_to_string(path).expect("讀原檔"), invalid);
    }
}
