//! 台服逆水寒每日福利桌面程式。
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod binding;
mod runtime;
mod schedule;
mod storage;
mod ui;

fn main() -> anyhow::Result<()> {
    let paths = storage::Paths::discover()?;
    let Some(_instance) = paths.acquire()? else {
        return Ok(());
    };
    match runtime::Runtime::load(paths) {
        Ok(runtime) => ui::run(runtime),
        Err(error) => {
            ui::show_error(format!("{error:#}"));
            Err(error)
        }
    }
}
