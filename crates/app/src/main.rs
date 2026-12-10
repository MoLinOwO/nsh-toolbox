//! 逆水寒丨工具箱桌面程式：台服每日福利、Discord 簽到與每週兌換碼。
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod binding;
#[cfg(windows)]
mod browser;
mod card_export;
mod codes;
mod member_cache;
mod runtime;
mod schedule;
mod storage;
mod summary;
mod theme;
mod theme_pack;
mod ui;
mod updater;

use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let paths = storage::Paths::discover()?;
    // 自動更新後，新版會比舊版早一點啟動；稍等舊版釋放單一實例鎖。
    let wait = std::env::args().any(|arg| arg == updater::AFTER_UPDATE_ARG);
    let deadline = Instant::now() + Duration::from_secs(15);
    let _instance = loop {
        match paths.acquire()? {
            Some(lock) => break lock,
            None if wait && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(300));
            }
            None => return Ok(()),
        }
    };
    updater::cleanup_old();
    if wait {
        // 舊版程序可能還在結束中、仍占用 .old 檔；稍後再清一次。
        std::thread::spawn(|| {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(500));
                updater::cleanup_old();
            }
        });
    }
    if let Err(error) = theme_pack::load(&paths.config.with_file_name("schools.json")) {
        let _ = storage::append(
            &paths.log,
            &format!("主題包讀取失敗，使用內建流派：{error:#}"),
        );
    }
    match runtime::Runtime::load(paths) {
        Ok(runtime) => ui::run(runtime),
        Err(error) => {
            ui::show_error(format!("{error:#}"));
            Err(error)
        }
    }
}
