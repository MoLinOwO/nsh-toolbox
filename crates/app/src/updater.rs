//! 從 GitHub Releases 檢查並更新同一安裝目錄內的執行檔。

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempPath};

/// 最新正式版的網頁；GitHub 以轉址告知最新標籤。走網頁而不呼叫 API，
/// 不受匿名 API 每個 IP 每小時 60 次的上限影響（超過時 API 回 403）。
const LATEST_RELEASE: &str = "https://github.com/MoLinOwO/nsh-toolbox/releases/latest";
/// 轉址目標裡標籤前面的路徑。
const TAG_PATH: &str = "/MoLinOwO/nsh-toolbox/releases/tag/";
/// 發行資產的下載位置，後面接標籤與檔名。
const DOWNLOAD_BASE: &str = "https://github.com/MoLinOwO/nsh-toolbox/releases/download";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE_BYTES: u64 = 64 * 1024 * 1024;
const UPDATE_LOCK: &str = ".nsh-benefits-update.lock";

/// 新程序接手更新後重新啟動時使用的參數。
pub(crate) const AFTER_UPDATE_ARG: &str = "--after-update";

#[cfg(all(windows, target_arch = "x86_64"))]
const PLATFORM: Option<Platform> = Some(Platform {
    app: "nsh-benefits-app-windows-x64.exe",
    cli: "nsh-benefits-windows-x64.exe",
    archive_cli: "nsh-benefits.exe",
    checksums: "SHA256SUMS-windows-x64.txt",
});
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PLATFORM: Option<Platform> = Some(Platform {
    app: "nsh-benefits-app-linux-x64",
    cli: "nsh-benefits-linux-x64",
    archive_cli: "nsh-benefits",
    checksums: "SHA256SUMS-linux-x64.txt",
});
#[cfg(not(all(any(windows, target_os = "linux"), target_arch = "x86_64")))]
const PLATFORM: Option<Platform> = None;

#[derive(Clone, Copy)]
struct Platform {
    app: &'static str,
    cli: &'static str,
    archive_cli: &'static str,
    checksums: &'static str,
}

/// 已確認比目前版本更新、含本平台應用程式資產的發行版本。
#[derive(Debug, Clone)]
pub(crate) struct Available {
    /// 去除標籤中的 `v` 前綴後顯示的版本。
    pub(crate) version: String,
    app_url: String,
    cli_url: String,
    checksums_url: String,
}

/// 取得編譯此桌面程式時使用的套件版本。
pub(crate) fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// 查詢 GitHub 最新正式版，只有版本較新時才回傳更新資訊。
///
/// # Errors
/// 連線、轉址目標、版本格式有問題時回傳錯誤。
pub(crate) fn check() -> Result<Option<Available>> {
    let platform = PLATFORM.context("此平台沒有自動更新資產")?;
    match latest_tag().context("查詢最新版本失敗")? {
        Some(tag) => select_release(&tag, current_version(), platform),
        None => Ok(None),
    }
}

/// 不跟隨 /releases/latest 的轉址，從 Location 取出最新正式版的標籤。
/// 還沒有任何正式版時 GitHub 回 404，視為沒有新版本。
fn latest_tag() -> Result<Option<String>> {
    let response = match agent(0).get(LATEST_RELEASE).call() {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    ensure!(
        response.status().is_redirection(),
        "GitHub 沒有轉址到最新版本（HTTP {}）",
        response.status()
    );
    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .context("GitHub 沒有提供最新版本的位置")?;
    tag_from_location(location)
}

/// 轉址目標是 /releases/tag/<標籤> 時取出標籤；轉到其他頁面時視為沒有正式版。
fn tag_from_location(location: &str) -> Result<Option<String>> {
    let path = location
        .strip_prefix("https://github.com")
        .unwrap_or(location);
    let Some(tag) = path.strip_prefix(TAG_PATH) else {
        return Ok(None);
    };
    // 標籤會組成下載網址，先確認是 vX.Y.Z。
    parse_version(tag)?;
    Ok(Some(tag.to_owned()))
}

fn parse_version(tag: &str) -> Result<[u64; 3]> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut version = [0; 3];
    for number in &mut version {
        let part = parts
            .next()
            .with_context(|| format!("版本格式無效：{tag}"))?;
        ensure!(
            !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()),
            "版本格式無效：{tag}"
        );
        *number = part
            .parse()
            .with_context(|| format!("版本數字超出範圍：{tag}"))?;
    }
    ensure!(parts.next().is_none(), "版本格式無效：{tag}");
    Ok(version)
}

fn select_release(tag: &str, current: &str, platform: Platform) -> Result<Option<Available>> {
    if parse_version(tag)? <= parse_version(current)? {
        return Ok(None);
    }
    let url = |name: &str| format!("{DOWNLOAD_BASE}/{tag}/{name}");
    Ok(Some(Available {
        version: tag.strip_prefix('v').unwrap_or(tag).to_owned(),
        app_url: url(platform.app),
        cli_url: url(platform.cli),
        checksums_url: url(platform.checksums),
    }))
}

pub(crate) fn http_agent() -> ureq::Agent {
    agent(10)
}

/// 「max_redirects」為 0 時不跟隨轉址，直接回傳 3xx 回應。
fn agent(max_redirects: u32) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(max_redirects)
        .timeout_global(Some(REQUEST_TIMEOUT))
        .max_idle_connections(0)
        .user_agent(format!("nsh-benefits/{}", current_version()))
        .build()
        .into()
}

fn download(agent: &ureq::Agent, url: &str, output: &mut dyn Write) -> Result<()> {
    let response = agent.get(url).call()?;
    ensure!(response.status().is_success(), "HTTP {}", response.status());
    let mut reader = response
        .into_body()
        .into_reader()
        .take(MAX_RESPONSE_BYTES + 1);
    let size = io::copy(&mut reader, output)?;
    ensure!(size <= MAX_RESPONSE_BYTES, "回應超過 64 MiB");
    Ok(())
}

fn parse_checksums(contents: &str) -> Result<HashMap<&str, &str>> {
    let mut checksums = HashMap::new();
    for (index, line) in contents.lines().enumerate() {
        let (hash, name) = line
            .split_once("  ")
            .filter(|(hash, name)| {
                hash.len() == 64
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && !name.is_empty()
            })
            .with_context(|| format!("SHA256SUMS 第 {} 行格式無效", index + 1))?;
        ensure!(
            checksums.insert(name, hash).is_none(),
            "SHA256SUMS 重複列出 {name}"
        );
    }
    Ok(checksums)
}

struct UpdateFile<'a> {
    target: PathBuf,
    asset: &'static str,
    url: &'a str,
}

struct StagedFile {
    target: PathBuf,
    backup: PathBuf,
    temp: TempPath,
}

/// 下載並驗證本平台的執行檔，成功後回傳更新完成的桌面程式路徑。
///
/// # Errors
/// 資產缺少、下載或驗證失敗時保留原檔。替換失敗時嘗試還原已移動的檔案。
pub(crate) fn install(available: &Available, out: &mut dyn FnMut(&str)) -> Result<PathBuf> {
    let platform = PLATFORM.context("此平台沒有自動更新資產")?;
    let exe = installed_app()?;
    let dir = exe.parent().context("找不到安裝目錄")?;
    let mut files = vec![UpdateFile {
        target: exe.clone(),
        asset: platform.app,
        url: &available.app_url,
    }];
    for path in cli_paths(&exe, dir, platform) {
        if regular_file_exists(&path)? {
            files.push(UpdateFile {
                target: path,
                asset: platform.cli,
                url: &available.cli_url,
            });
        }
    }

    let agent = http_agent();
    out("下載 SHA-256 校驗清單");
    let mut contents = Vec::new();
    download(&agent, &available.checksums_url, &mut contents).context("下載校驗清單失敗")?;
    let checksums = parse_checksums(std::str::from_utf8(&contents)?)?;
    let staged = stage_files(dir, files, &checksums, |file, output| {
        out(&format!("下載並驗證 {}", file.asset));
        download(&agent, file.url, output)
    })?;
    out("替換執行檔");
    let _lock = lock_installation(dir)?;
    replace_files(staged)?;
    Ok(exe)
}

fn installed_app() -> Result<PathBuf> {
    let path = std::env::current_exe().context("找不到目前執行檔")?;
    let dir = path.parent().context("找不到安裝目錄")?.canonicalize()?;
    let exe = path.canonicalize().context("無法解析目前執行檔路徑")?;
    ensure!(exe.parent() == Some(dir.as_path()), "執行檔指向安裝目錄外");
    Ok(exe)
}

fn cli_paths(exe: &Path, dir: &Path, platform: Platform) -> impl Iterator<Item = PathBuf> + Clone {
    [platform.archive_cli, platform.cli]
        .into_iter()
        .filter(|name| {
            exe.file_name().is_some_and(|app| {
                if cfg!(windows) {
                    !app.eq_ignore_ascii_case(name)
                } else {
                    app != *name
                }
            })
        })
        .map(|name| dir.join(name))
}

fn regular_file_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            ensure!(metadata.is_file(), "路徑不是一般檔案：{}", path.display());
            Ok(true)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error).with_context(|| format!("無法讀取 {}", path.display())),
    }
}

fn lock_installation(dir: &Path) -> Result<File> {
    let path = dir.join(UPDATE_LOCK);
    regular_file_exists(&path)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .context("無法開啟安裝目錄的更新鎖")?;
    lock.try_lock()
        .context("無法鎖定安裝目錄，請確認沒有其他更新作業")?;
    Ok(lock)
}

fn stage_files(
    dir: &Path,
    files: Vec<UpdateFile<'_>>,
    checksums: &HashMap<&str, &str>,
    mut fetch: impl FnMut(&UpdateFile<'_>, &mut File) -> Result<()>,
) -> Result<Vec<StagedFile>> {
    let mut staged = Vec::with_capacity(files.len());
    for file in files {
        let expected = checksums
            .get(file.asset)
            .with_context(|| format!("缺少 {} 的 SHA-256", file.asset))?;
        let mut temp = NamedTempFile::new_in(dir).context("無法在安裝目錄建立暫存檔")?;
        fetch(&file, temp.as_file_mut()).with_context(|| format!("無法下載 {}", file.asset))?;
        temp.as_file_mut().rewind()?;
        let mut hash = Sha256::new();
        io::copy(temp.as_file_mut(), &mut hash)?;
        ensure!(
            expected.eq_ignore_ascii_case(&format!("{:x}", hash.finalize())),
            "{} 的 SHA-256 不符",
            file.asset
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        temp.as_file().sync_all()?;
        staged.push(StagedFile {
            backup: file.target.with_added_extension("old"),
            target: file.target,
            temp: temp.into_temp_path(),
        });
    }
    Ok(staged)
}

fn replace_files(staged: Vec<StagedFile>) -> Result<()> {
    for file in &staged {
        ensure!(
            regular_file_exists(&file.target)?,
            "找不到原檔 {}",
            file.target.display()
        );
        ensure!(
            !regular_file_exists(&file.backup)?,
            "已有更新備份 {}，請重新啟動程式後再試",
            file.backup.display()
        );
    }

    let mut backups = Vec::with_capacity(staged.len());
    for StagedFile {
        target,
        backup,
        temp,
    } in staged
    {
        let result = fs::rename(&target, &backup)
            .with_context(|| format!("無法備份 {}", target.display()))
            .and_then(|()| {
                let result = temp
                    .persist(&target)
                    .map_err(io::Error::from)
                    .with_context(|| format!("無法替換 {}", target.display()));
                backups.push((target, backup));
                result
            });
        if let Err(mut error) = result {
            for (target, backup) in backups.into_iter().rev() {
                if let Err(restore) = fs::rename(&backup, &target) {
                    error = error.context(format!(
                        "無法從 {} 還原 {}：{restore}",
                        backup.display(),
                        target.display()
                    ));
                }
            }
            return Err(error);
        }
    }
    Ok(())
}

/// 直接啟動更新後的應用程式，由呼叫端安排舊程序退出。
///
/// # Errors
/// 無法啟動新程序時回傳錯誤。
pub(crate) fn relaunch(exe: &Path) -> Result<()> {
    Command::new(exe)
        .arg(AFTER_UPDATE_ARG)
        .spawn()
        .with_context(|| format!("無法啟動 {}", exe.display()))?;
    Ok(())
}

/// 清除已替換的程式備份。若備份仍被使用，留待下次啟動清除。
pub(crate) fn cleanup_old() {
    let (Some(platform), Ok(exe)) = (PLATFORM, installed_app()) else {
        return;
    };
    if let Some(dir) = exe.parent() {
        let targets = std::iter::once(exe.clone()).chain(cli_paths(&exe, dir, platform));
        cleanup_backups(dir, targets);
    }
}

fn cleanup_backups(dir: &Path, targets: impl Iterator<Item = PathBuf> + Clone) {
    if !targets.clone().any(|path| {
        regular_file_exists(&path.with_added_extension("old")).is_ok_and(|exists| exists)
    }) {
        return;
    }
    let Ok(_lock) = lock_installation(dir) else {
        return;
    };
    for target in targets {
        let backup = target.with_added_extension("old");
        if regular_file_exists(&target).is_ok_and(|exists| exists)
            && regular_file_exists(&backup).is_ok_and(|exists| exists)
        {
            let _ = fs::remove_file(backup);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_PLATFORM: Platform = Platform {
        app: "app-test.exe",
        cli: "cli-test.exe",
        archive_cli: "cli.exe",
        checksums: "SHA256SUMS-test.txt",
    };

    #[test]
    fn versions_compare_numerically() -> Result<()> {
        assert!(parse_version("v0.3.0")? > parse_version("0.2.0")?);
        assert!(parse_version("0.10.0")? > parse_version("0.9.9")?);
        for invalid in [
            "0.3",
            "1.0.0-beta",
            "1.0.0+build",
            "+1.0.0",
            "1.0.0.0",
            "1..0",
        ] {
            assert!(parse_version(invalid).is_err(), "accepted {invalid}");
        }
        Ok(())
    }

    #[test]
    fn builds_platform_download_urls_only_for_a_newer_release() -> Result<()> {
        let update = select_release("v0.3.0", "0.2.0", TEST_PLATFORM)?
            .context("expected a newer version")?;
        assert_eq!(update.version, "0.3.0");
        let url = |name: &str| format!("{DOWNLOAD_BASE}/v0.3.0/{name}");
        assert_eq!(update.app_url, url(TEST_PLATFORM.app));
        assert_eq!(update.cli_url, url(TEST_PLATFORM.cli));
        assert_eq!(update.checksums_url, url(TEST_PLATFORM.checksums));
        assert!(select_release("v0.3.0", "0.3.0", TEST_PLATFORM)?.is_none());
        assert!(select_release("v0.3.0", "0.3.1", TEST_PLATFORM)?.is_none());
        Ok(())
    }

    #[test]
    fn reads_the_tag_from_the_latest_release_redirect() -> Result<()> {
        let tag = |location: &str| tag_from_location(location);
        assert_eq!(
            tag("https://github.com/MoLinOwO/nsh-toolbox/releases/tag/v0.4.2")?.as_deref(),
            Some("v0.4.2")
        );
        assert_eq!(
            tag("/MoLinOwO/nsh-toolbox/releases/tag/v1.10.0")?.as_deref(),
            Some("v1.10.0")
        );
        assert_eq!(
            tag("https://github.com/MoLinOwO/nsh-toolbox/releases")?,
            None
        );
        for bad in ["v0.4.2/../../x", "v0.4.2?x=1", "latest"] {
            assert!(
                tag(&format!("https://github.com{TAG_PATH}{bad}")).is_err(),
                "accepted {bad}"
            );
        }
        Ok(())
    }

    #[test]
    fn parses_sha256sum_text_and_rejects_bad_entries() -> Result<()> {
        let hash = format!("{:x}", Sha256::digest(b"new"));
        let contents = format!("{hash}  a name\r\n{hash}  cli\r\n");
        assert_eq!(
            parse_checksums(&contents)?.get("a name"),
            Some(&hash.as_str())
        );
        assert!(parse_checksums("bad  app").is_err());
        assert!(parse_checksums(&format!("{hash} app")).is_err());
        assert!(parse_checksums(&format!("{hash}  app\n{hash}  app\n")).is_err());
        Ok(())
    }

    fn installed_files(dir: &Path) -> Result<Vec<UpdateFile<'static>>> {
        [
            ("app.exe", TEST_PLATFORM.app),
            (TEST_PLATFORM.archive_cli, TEST_PLATFORM.cli),
        ]
        .into_iter()
        .map(|(name, asset)| {
            let target = dir.join(name);
            fs::write(&target, b"original")?;
            Ok(UpdateFile {
                target,
                asset,
                url: "",
            })
        })
        .collect()
    }

    fn stage_test_files(
        dir: &Path,
        files: Vec<UpdateFile<'_>>,
        cli_bytes: &[u8],
    ) -> Result<Vec<StagedFile>> {
        let hash = format!("{:x}", Sha256::digest(b"updated"));
        let checksums = HashMap::from([
            (TEST_PLATFORM.app, hash.as_str()),
            (TEST_PLATFORM.cli, hash.as_str()),
        ]);
        stage_files(dir, files, &checksums, |file, output| {
            let data = if file.asset == TEST_PLATFORM.app {
                b"updated"
            } else {
                cli_bytes
            };
            output.write_all(data)?;
            Ok(())
        })
    }

    #[test]
    fn replaces_both_files_and_cleans_only_their_backups() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let dir = dir.path();
        let files = installed_files(dir)?;
        let app = files[0].target.clone();
        let cli = files[1].target.clone();
        let unrelated = dir.join("unrelated.old");
        let unrelated_original = dir.join("unrelated");
        fs::write(&unrelated, b"keep")?;
        fs::write(unrelated_original, b"keep")?;
        let targets = [app, cli];
        let staged = stage_test_files(dir, files, b"updated")?;
        replace_files(staged)?;
        for target in &targets {
            assert_eq!(fs::read(target)?, b"updated");
            assert_eq!(fs::read(target.with_added_extension("old"))?, b"original");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(fs::metadata(target)?.permissions().mode() & 0o777, 0o755);
            }
        }
        cleanup_backups(dir, targets.iter().cloned());
        for target in &targets {
            assert!(!target.with_added_extension("old").try_exists()?);
        }
        assert_eq!(fs::read(unrelated)?, b"keep");
        Ok(())
    }

    #[test]
    fn bad_cli_hash_leaves_both_originals_untouched() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let files = installed_files(dir.path())?;
        let targets: Vec<_> = files.iter().map(|file| file.target.clone()).collect();
        let result = stage_test_files(dir.path(), files, b"corrupt CLI").and_then(replace_files);
        let error = result.expect_err("a bad CLI hash must abort the entire update");
        assert!(error.to_string().contains("SHA-256"));
        for target in targets {
            assert_eq!(fs::read(&target)?, b"original");
            assert!(!target.with_added_extension("old").try_exists()?);
        }
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn restores_both_originals_if_the_second_replacement_fails() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let files = installed_files(dir.path())?;
        let targets: Vec<_> = files.iter().map(|file| file.target.clone()).collect();
        let staged = stage_test_files(dir.path(), files, b"updated")?;
        fs::remove_file(&staged[1].temp)?;
        assert!(replace_files(staged).is_err());
        for target in targets {
            assert_eq!(fs::read(&target)?, b"original");
            assert!(!target.with_added_extension("old").try_exists()?);
        }
        assert_eq!(fs::read_dir(dir.path())?.count(), 2);
        Ok(())
    }
}
