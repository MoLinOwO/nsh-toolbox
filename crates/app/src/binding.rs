//! 帳號綁定入口：沿用核心的一鍵綁定流程。
use anyhow::Result;
use nsh_benefits_core::{Client, bind_with_new_browser};
use std::{path::Path, time::Duration};

/// 等待使用者完成登入、驗證碼與角色綁定的上限。
const WAIT: Duration = Duration::from_secs(600);

pub(crate) fn bind(store_path: &Path, profile_dir: &Path, out: &mut dyn FnMut(&str)) -> Result<()> {
    bind_with_new_browser(&Client::live(), store_path, profile_dir, WAIT, out)?;
    Ok(())
}
