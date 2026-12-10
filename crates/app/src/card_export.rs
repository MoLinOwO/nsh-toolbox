//! 匯出角色名片圖片（PNG 或 SVG）。版面依角色流派配色，放入流派人物圖、頭像與使用者勾選的內容；
//! PNG 由同一份 SVG 以兩倍解析度繪製。
use anyhow::{Context, Result};
use base64::{Engine, engine::general_purpose::STANDARD};
use resvg::{tiny_skia, usvg};
use std::{fmt::Write as _, io::Write as _, path::Path};

const WIDTH: f32 = 1000.;
const PAD: f32 = 56.;
/// PNG 相對 SVG 尺寸的倍率。
const SCALE: u32 = 2;
/// 名字、數值與內文用微軟正黑體，簽名用新細明體：兩者都是 Windows 內建、收字最多的中文字體。
/// Linux 上依序改用思源黑體、思源宋體。字體沒有的字（符號、日文、表情）由繪圖程式自動改用其他已安裝字體。
const SANS: &str =
    "'Microsoft JhengHei UI', 'Microsoft JhengHei', 'Noto Sans CJK TC', 'Noto Sans TC', sans-serif";
const MING: &str = "PMingLiU, MingLiU, 'Noto Serif CJK TC', 'Noto Serif TC', serif";
const INK: u32 = 0x0c1114;
const TEXT: u32 = 0xf4eee0;
const MUTED: u32 = 0x9aa5a3;

/// 匯出的圖片格式。
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    #[default]
    Png,
    Svg,
}

impl Format {
    pub const ALL: [Self; 2] = [Self::Png, Self::Svg];

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Svg => "svg",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG 圖片",
            Self::Svg => "SVG 向量圖",
        }
    }
}

/// 名片內容：只放使用者選擇分享的欄位。圖片都是 PNG。
#[derive(Default)]
pub(crate) struct Sheet {
    pub name: String,
    pub school: Option<String>,
    pub title: Option<String>,
    /// 伺服器、幫會、UID。
    pub identity: Vec<(String, String)>,
    pub signature: Option<String>,
    /// 以大字顯示的數值，例如角色等級、累計登入。
    pub stats: Vec<(String, String)>,
    /// 各玩法段位。
    pub ranks: Vec<(String, String)>,
    pub details: Vec<(String, String)>,
    /// 會員福利、攜友活動等清單：（標題, 列）。
    pub sections: Vec<(String, Vec<(String, String)>)>,
    pub avatar: Option<Vec<u8>>,
    pub art: Option<Vec<u8>>,
    pub icon: Option<Vec<u8>>,
    /// 流派主色與次色（0xRRGGBB）。
    pub accent: u32,
    pub secondary: u32,
    /// 頁尾的匯出日期。
    pub date: String,
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn hex(color: u32) -> String {
    format!("#{color:06x}")
}

/// 兩色依比例混合；t=0 為 a，t=1 為 b。
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xff) as f32, ((b >> shift) & 0xff) as f32);
        ((x + (y - x) * t).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

fn png_href(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", STANDARD.encode(png))
}

// ponytail: 以 ASCII 半字寬、其他一字寬估算文字寬度，不依賴字型度量；極端字型下可能略寬或略窄。
fn width(text: &str, size: f32) -> f32 {
    text.chars()
        .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
        .sum::<f32>()
        * size
}

/// 依估算寬度自動換行；不丟棄任何字。
fn wrap(text: &str, size: f32, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for c in paragraph.chars().filter(|c| !c.is_control()) {
            if !line.is_empty() && width(&line, size) + width(&c.to_string(), size) > max {
                lines.push(std::mem::take(&mut line));
            }
            line.push(c);
        }
        lines.push(line);
    }
    lines
}

/// 寫入一行文字。
#[allow(clippy::too_many_arguments)]
fn text(
    out: &mut String,
    x: f32,
    y: f32,
    size: f32,
    color: u32,
    family: &str,
    extra: &str,
    value: &str,
) {
    let _ = write!(
        out,
        r#"<text x="{x:.1}" y="{y:.1}" font-size="{size}" fill="{}" font-family="{family}" {extra}>{}</text>"#,
        hex(color),
        escape(value)
    );
}

/// 小標題：主色短線加文字，回傳下一列的起點。
fn heading(out: &mut String, y: f32, accent: u32, title: &str) -> f32 {
    let _ = write!(
        out,
        r#"<rect x="{PAD}" y="{:.1}" width="4" height="20" rx="2" fill="{}"/>"#,
        y,
        hex(accent)
    );
    text(
        out,
        PAD + 16.,
        y + 17.,
        19.,
        TEXT,
        SANS,
        r#"font-weight="bold""#,
        title,
    );
    y + 40.
}

/// 標籤膠囊，回傳寬度。
fn chip(
    out: &mut String,
    x: f32,
    y: f32,
    label: &str,
    icon: Option<&[u8]>,
    fill: &str,
    color: u32,
) -> f32 {
    let icon_space = if icon.is_some() { 24. } else { 0. };
    let w = width(label, 15.) + 30. + icon_space;
    let _ = write!(
        out,
        r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="34" rx="17" {fill}/>"#
    );
    if let Some(icon) = icon {
        let _ = write!(
            out,
            r#"<image x="{:.1}" y="{:.1}" width="22" height="22" href="{}"/>"#,
            x + 12.,
            y + 6.,
            png_href(icon)
        );
    }
    text(
        out,
        x + 15. + icon_space,
        y + 23.,
        15.,
        color,
        SANS,
        "",
        label,
    );
    w
}

/// 名片的 SVG 原始碼。
pub(crate) fn render(sheet: &Sheet) -> String {
    let accent = sheet.accent;
    let bright = mix(accent, 0xffffff, 0.35);
    let mut body = String::new();

    text(
        &mut body,
        PAD,
        66.,
        14.,
        bright,
        SANS,
        r#"letter-spacing="6""#,
        "逆水寒 · 角色名片",
    );
    let _ = write!(
        body,
        r#"<rect x="{PAD}" y="80" width="56" height="2" fill="{}"/>"#,
        hex(accent)
    );

    // 頭像：圓形裁切，外圈主色、再外一圈次色。
    let (cx, cy, r) = (PAD + 76., 196., 72.);
    let _ = write!(
        body,
        r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{}"/>"#,
        hex(mix(accent, INK, 0.7))
    );
    match (&sheet.avatar, &sheet.icon) {
        (Some(png), _) => {
            let _ = write!(
                body,
                r#"<image x="{}" y="{}" width="{}" height="{}" href="{}" clip-path="url(#avatar)" preserveAspectRatio="xMidYMid slice"/>"#,
                cx - r,
                cy - r,
                r * 2.,
                r * 2.,
                png_href(png)
            );
        }
        (None, Some(icon)) => {
            let _ = write!(
                body,
                r#"<image x="{}" y="{}" width="{}" height="{}" href="{}"/>"#,
                cx - r * 0.6,
                cy - r * 0.6,
                r * 1.2,
                r * 1.2,
                png_href(icon)
            );
        }
        (None, None) => {}
    }
    let _ = write!(
        body,
        r#"<circle cx="{cx}" cy="{cy}" r="{}" fill="none" stroke="{}" stroke-width="3"/><circle cx="{cx}" cy="{cy}" r="{}" fill="none" stroke="{}" stroke-opacity="0.5"/>"#,
        r + 4.,
        hex(accent),
        r + 12.,
        hex(sheet.secondary)
    );

    // 名字、流派與稱號、身分。
    let x0 = PAD + 180.;
    let room = WIDTH - x0 - PAD;
    let mut y = 166.;
    for line in wrap(&sheet.name, 52., room) {
        text(
            &mut body,
            x0,
            y,
            52.,
            TEXT,
            SANS,
            r#"font-weight="bold""#,
            &line,
        );
        y += 60.;
    }
    y -= 38.;
    let mut x = x0;
    if let Some(school) = &sheet.school {
        let fill = format!(r#"fill="{}" fill-opacity="0.28""#, hex(accent));
        x += chip(&mut body, x, y, school, sheet.icon.as_deref(), &fill, TEXT) + 10.;
    }
    if let Some(title) = &sheet.title {
        let fill = format!(r#"fill="none" stroke="{}""#, hex(bright));
        chip(&mut body, x, y, title, None, &fill, bright);
    }
    if sheet.school.is_some() || sheet.title.is_some() {
        y += 70.;
    } else {
        y += 16.;
    }
    let mut line = String::new();
    let mut line_width = 0.;
    let flush = |body: &mut String, line: &mut String, y: &mut f32| {
        let _ = write!(
            body,
            r#"<text x="{x0}" y="{y:.1}" font-size="17" font-family="{SANS}">{line}</text>"#
        );
        line.clear();
        *y += 30.;
    };
    for (label, value) in &sheet.identity {
        let item = width(label, 17.) + width(value, 17.) + 46.;
        if !line.is_empty() && line_width + item > room {
            flush(&mut body, &mut line, &mut y);
            line_width = 0.;
        }
        let _ = write!(
            line,
            r#"<tspan fill="{}">{}</tspan><tspan fill="{}" dx="8">{}</tspan><tspan dx="28"> </tspan>"#,
            hex(MUTED),
            escape(label),
            hex(TEXT),
            escape(value)
        );
        line_width += item;
    }
    if !line.is_empty() {
        flush(&mut body, &mut line, &mut y);
    }
    y = y.max(cy + r + 40.);

    if let Some(signature) = &sheet.signature {
        text(
            &mut body,
            PAD - 4.,
            y + 38.,
            64.,
            accent,
            MING,
            r#"fill-opacity="0.7""#,
            "「",
        );
        let lines = wrap(signature, 23., WIDTH - PAD * 2. - 60.);
        for (i, line) in lines.iter().enumerate() {
            text(
                &mut body,
                PAD + 52.,
                y + 30. + i as f32 * 36.,
                24.,
                0xe2d8c4,
                MING,
                "",
                line,
            );
        }
        y += 30. + lines.len() as f32 * 36. + 18.;
    }

    // 數值方塊：每列最多四個。
    for row in sheet.stats.chunks(4) {
        let gap = 16.;
        let w = (WIDTH - PAD * 2. - gap * (row.len() as f32 - 1.)) / row.len() as f32;
        for (i, (label, value)) in row.iter().enumerate() {
            let x = PAD + i as f32 * (w + gap);
            let _ = write!(
                body,
                r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="112" rx="16" fill="{}" fill-opacity="0.07" stroke="{}" stroke-opacity="0.35"/>"#,
                hex(0xffffff),
                hex(accent)
            );
            let size = (40_f32).min((w - 40.) / width(value, 1.).max(1.));
            text(
                &mut body,
                x + 20.,
                y + 60.,
                size,
                bright,
                SANS,
                r#"font-weight="bold""#,
                value,
            );
            text(&mut body, x + 20., y + 92., 15., MUTED, SANS, "", label);
        }
        y += 112. + gap;
    }

    // 段位徽章：寬度依文字，排不下就換列。
    if !sheet.ranks.is_empty() {
        y = heading(&mut body, y + 14., accent, "段位");
        let mut x = PAD;
        for (label, value) in &sheet.ranks {
            let w = width(value, 22.).max(width(label, 14.)) + 44.;
            if x > PAD && x + w > WIDTH - PAD {
                x = PAD;
                y += 92.;
            }
            let _ = write!(
                body,
                r#"<rect x="{x:.1}" y="{y:.1}" width="{w:.1}" height="78" rx="14" fill="{}" fill-opacity="0.16" stroke="{}" stroke-opacity="0.5"/>"#,
                hex(accent),
                hex(accent)
            );
            text(&mut body, x + 22., y + 28., 14., MUTED, SANS, "", label);
            text(
                &mut body,
                x + 22.,
                y + 60.,
                22.,
                TEXT,
                SANS,
                r#"font-weight="bold""#,
                value,
            );
            x += w + 12.;
        }
        y += 100.;
    }

    // 其他資料：兩欄。
    if !sheet.details.is_empty() {
        y = heading(&mut body, y + 6., accent, "角色資料");
        let column = (WIDTH - PAD * 2. - 32.) / 2.;
        for pair in sheet.details.chunks(2) {
            let mut height: f32 = 0.;
            for (i, (label, value)) in pair.iter().enumerate() {
                let x = PAD + i as f32 * (column + 32.);
                text(&mut body, x, y + 16., 14., MUTED, SANS, "", label);
                let lines = wrap(value, 19., column);
                for (n, line) in lines.iter().enumerate() {
                    text(
                        &mut body,
                        x,
                        y + 44. + n as f32 * 26.,
                        19.,
                        TEXT,
                        SANS,
                        "",
                        line,
                    );
                }
                height = height.max(30. + lines.len() as f32 * 26.);
            }
            y += height + 18.;
        }
    }

    // 清單：名稱在左、內容在右。
    for (title, rows) in &sheet.sections {
        if rows.is_empty() {
            continue;
        }
        y = heading(&mut body, y + 10., accent, title);
        let label_width = 190.;
        for (label, value) in rows {
            let labels = wrap(label, 16., label_width - 16.);
            let values = wrap(value, 16., WIDTH - PAD * 2. - label_width);
            for (n, line) in labels.iter().enumerate() {
                text(
                    &mut body,
                    PAD,
                    y + 18. + n as f32 * 24.,
                    16.,
                    MUTED,
                    SANS,
                    "",
                    line,
                );
            }
            for (n, line) in values.iter().enumerate() {
                text(
                    &mut body,
                    PAD + label_width,
                    y + 18. + n as f32 * 24.,
                    16.,
                    TEXT,
                    SANS,
                    "",
                    line,
                );
            }
            y += labels.len().max(values.len()) as f32 * 24. + 14.;
            let _ = write!(
                body,
                r#"<rect x="{PAD}" y="{:.1}" width="{}" height="1" fill="{}" fill-opacity="0.08"/>"#,
                y - 7.,
                WIDTH - PAD * 2.,
                hex(0xffffff)
            );
        }
        y += 8.;
    }

    // 頁尾。
    y += 24.;
    let _ = write!(
        body,
        r#"<rect x="{PAD}" y="{y:.1}" width="{}" height="1" fill="{}" fill-opacity="0.4"/>"#,
        WIDTH - PAD * 2.,
        hex(accent)
    );
    text(
        &mut body,
        PAD,
        y + 34.,
        14.,
        MUTED,
        SANS,
        r#"letter-spacing="2""#,
        "逆水寒丨工具箱",
    );
    text(
        &mut body,
        WIDTH - PAD,
        y + 34.,
        14.,
        MUTED,
        SANS,
        r#"text-anchor="end""#,
        &sheet.date,
    );
    let height = (y + 64.).ceil();

    // 背景、光暈、流派人物圖（往左、往下淡出）與遠山。
    let art = sheet.art.as_ref().map_or_else(String::new, |png| {
        format!(
            r#"<g mask="url(#fade-down)"><image x="{}" y="0" width="420" height="560" href="{}" opacity="0.5" mask="url(#fade-left)" preserveAspectRatio="xMidYMin meet"/></g>"#,
            WIDTH - 420.,
            png_href(png)
        )
    });
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{height}" viewBox="0 0 {WIDTH} {height}"><title>{name}的角色名片</title><defs><linearGradient id="bg" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{ink}"/></linearGradient><radialGradient id="glow" cx="0.15" cy="0.08" r="0.6"><stop offset="0" stop-color="{accent}" stop-opacity="0.35"/><stop offset="1" stop-color="{accent}" stop-opacity="0"/></radialGradient><linearGradient id="left" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#000"/><stop offset="0.55" stop-color="#fff"/></linearGradient><linearGradient id="down" x1="0" y1="0" x2="0" y2="1"><stop offset="0.6" stop-color="#fff"/><stop offset="1" stop-color="#000"/></linearGradient><mask id="fade-left"><rect x="{art_x}" y="0" width="420" height="560" fill="url(#left)"/></mask><mask id="fade-down"><rect x="{art_x}" y="0" width="420" height="560" fill="url(#down)"/></mask><linearGradient id="hill-far" x1="0" y1="0" x2="0" y2="1"><stop offset="0.3" stop-color="{second}" stop-opacity="0.07"/><stop offset="1" stop-color="{second}" stop-opacity="0"/></linearGradient><linearGradient id="hill-near" x1="0" y1="0" x2="0" y2="1"><stop offset="0.3" stop-color="{accent}" stop-opacity="0.06"/><stop offset="1" stop-color="{accent}" stop-opacity="0"/></linearGradient><clipPath id="avatar"><circle cx="{cx}" cy="{cy}" r="{r}"/></clipPath></defs><rect width="{WIDTH}" height="{height}" rx="24" fill="url(#bg)"/><rect width="{WIDTH}" height="{height}" rx="24" fill="url(#glow)"/>{art}<path d="M0 360 C140 300 230 340 330 310 S520 250 640 300 S860 330 1000 270 V520 H0 Z" fill="url(#hill-far)"/><path d="M0 400 C160 350 300 390 420 360 S700 320 820 360 S940 380 1000 350 V560 H0 Z" fill="url(#hill-near)"/><rect x="1" y="1" width="{inner_w}" height="{inner_h}" rx="23" fill="none" stroke="{accent}" stroke-opacity="0.45"/>{body}</svg>"##,
        name = escape(&sheet.name),
        top = hex(mix(accent, INK, 0.78)),
        ink = hex(INK),
        accent = hex(accent),
        second = hex(sheet.secondary),
        art_x = WIDTH - 420.,
        inner_w = WIDTH - 2.,
        inner_h = height - 2.,
    )
}

/// 以系統安裝的字體排好版面；文字在這一步就變成字形外框。
fn layout(svg: &str) -> Result<usvg::Tree> {
    let mut options = usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    usvg::Tree::from_str(svg, &options).context("無法解析名片圖")
}

/// 以兩倍解析度繪製成 PNG。
fn rasterize(tree: &usvg::Tree) -> Result<Vec<u8>> {
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width() * SCALE, size.height() * SCALE)
        .context("名片圖尺寸無效")?;
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(SCALE as f32, SCALE as f32),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().context("無法編碼 PNG")
}

/// 依格式寫檔；先寫暫存檔再取代，不會留下寫到一半的檔案。
/// SVG 也輸出排好的字形外框，不依賴開啟它的程式有沒有相同字體，顯示結果與 PNG 一致。
pub(crate) fn save(path: &Path, format: Format, sheet: &Sheet) -> Result<()> {
    let tree = layout(&render(sheet))?;
    let bytes = match format {
        Format::Svg => tree.to_string(&usvg::WriteOptions::default()).into_bytes(),
        Format::Png => rasterize(&tree)?,
    };
    let mut file = tempfile::NamedTempFile::new_in(path.parent().context("缺少匯出目錄")?)?;
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> Sheet {
        Sheet {
            name: "角色<&>".into(),
            school: Some("素問".into()),
            title: Some("把酒臨風".into()),
            identity: vec![
                ("伺服器".into(), "緣定今生".into()),
                ("UID".into(), "20481024".into()),
            ],
            signature: Some("江".repeat(160)),
            stats: vec![("角色等級".into(), "87".into())],
            ranks: vec![("副本".into(), "宗師三階".into())],
            sections: vec![("會員福利".into(), vec![("日禮包".into(), "已領取".into())])],
            accent: 0x66c2a5,
            secondary: 0x8fa8d8,
            date: "2026-12-10".into(),
            ..Sheet::default()
        }
    }

    #[test]
    fn svg_escapes_text_and_keeps_every_character() {
        let svg = render(&sheet());
        assert!(svg.contains("角色&lt;&amp;&gt;"));
        assert!(!svg.contains("<&>"));
        assert_eq!(svg.matches('江').count(), 160, "換行不丟字");
        assert!(svg.contains("20481024") && svg.contains("宗師三階") && svg.contains("日禮包"));
        assert!(usvg::Tree::from_str(&svg, &usvg::Options::default()).is_ok());
    }

    #[test]
    fn png_and_svg_are_written_in_the_chosen_format() {
        let dir = tempfile::tempdir().expect("目錄");
        for format in Format::ALL {
            let path = dir.path().join(format!("名片.{}", format.extension()));
            save(&path, format, &sheet()).expect("匯出");
            let bytes = std::fs::read(&path).expect("讀取");
            match format {
                Format::Png => assert!(bytes.starts_with(b"\x89PNG")),
                Format::Svg => {
                    let svg = String::from_utf8(bytes).expect("UTF-8");
                    assert!(svg.starts_with("<svg"));
                    assert!(!svg.contains("<text"), "SVG 的文字要轉成外框");
                }
            }
        }
    }
}
