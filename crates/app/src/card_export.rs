//! 匯出自包含的 SVG 名片。只接收使用者選擇分享的欄位。
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{fmt::Write as _, io::Write as _, path::Path};

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// ponytail: 依中文字寬估算自動換行，避免依賴作業系統的字型度量。
fn lines(value: &str, max: usize) -> Vec<String> {
    let mut result = Vec::new();
    for paragraph in value.lines() {
        let mut line = String::new();
        let mut width = 0;
        for c in paragraph.chars().filter(|c| !c.is_control()) {
            let n = if c.is_ascii() { 1 } else { 2 };
            if width + n > max {
                result.push(std::mem::take(&mut line));
                width = 0;
            }
            line.push(c);
            width += n;
        }
        result.push(line);
    }
    result
}

pub(crate) fn save(
    path: &Path,
    name: &str,
    rows: &[(String, String)],
    avatar: Option<&[u8]>,
) -> Result<()> {
    let mut text = String::new();
    let offset = if let Some(png) = avatar {
        writeln!(
            text,
            r#"<image x="40" y="42" width="60" height="60" href="data:image/png;base64,{}"/>"#,
            STANDARD.encode(png)
        )?;
        116
    } else {
        40
    };
    let mut y = 76;
    for line in lines(name, if avatar.is_some() { 32 } else { 36 }) {
        writeln!(
            text,
            r##"<text x="{offset}" y="{y}" font-size="32" font-weight="bold" fill="#f4f2e8">{}</text>"##,
            escape(&line)
        )?;
        y += 43;
    }
    for (label, value) in rows {
        writeln!(text, r##"<path d="M40 {y}h640" stroke="#475458"/>"##)?;
        y += 25;
        for line in lines(label, 74) {
            writeln!(
                text,
                r##"<text x="40" y="{y}" font-size="16" fill="#b5d4cb">{}</text>"##,
                escape(&line)
            )?;
            y += 21;
        }
        y += 7;
        for line in lines(value, 56) {
            writeln!(
                text,
                r##"<text x="40" y="{y}" font-size="20" fill="#f4f2e8">{}</text>"##,
                escape(&line)
            )?;
            y += 27;
        }
        y += 9;
    }
    let height = y + 22;
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="720" height="{height}" viewBox="0 0 720 {height}"><title>{}的角色名片</title><rect width="720" height="{height}" rx="16" fill="#1b2529"/><path d="M40 24h72" stroke="#d1ae73" stroke-width="4"/><g font-family="Microsoft JhengHei UI,Noto Sans CJK TC,sans-serif">{text}</g></svg>"##,
        escape(name)
    );
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("缺少匯出目錄")?)?;
    file.write_all(svg.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn share_card_escapes_text_and_wraps_without_discarding_values() {
        let dir = tempfile::tempdir().expect("目錄");
        let path = dir.path().join("名片.svg");
        let long = "江".repeat(160);
        save(
            &path,
            "角色<&",
            &[("簽名".into(), format!("<script>{long}"))],
            None,
        )
        .expect("匯出");
        let svg = std::fs::read_to_string(path).expect("讀取");
        assert!(!svg.contains("<script>"));
        assert!(svg.contains("角色&lt;&amp;"));
        assert_eq!(svg.matches('江').count(), 160);
        assert!(!svg.contains("UID"));
    }
}
