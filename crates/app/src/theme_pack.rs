//! 可獨立更新的流派清單與圖示。安裝完成後於下次啟動載入。
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use gpui_kit::{Image, ImageFormat};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
    sync::{Arc, OnceLock},
};

const BUILTIN: &[u8] = include_bytes!("../../../themes/schools.json");
const URL: &str = "https://raw.githubusercontent.com/MoLinOwO/nsh-toolbox/main/themes/schools.json";
const LIMIT: u64 = 8 * 1024 * 1024;
static SCHOOLS: OnceLock<Vec<School>> = OnceLock::new();

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct Accent(pub(super) usize);

impl TryFrom<String> for Accent {
    type Error = &'static str;
    fn try_from(id: String) -> Result<Self, Self::Error> {
        Self::all()
            .find(|accent| accent.key() == id)
            .ok_or("未知流派")
    }
}
impl From<Accent> for String {
    fn from(accent: Accent) -> Self {
        accent.key().into()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Tones {
    pub dark: u32,
    pub light: u32,
    pub secondary: u32,
}
struct School {
    id: String,
    name: String,
    tones: Tones,
    icon: Arc<Image>,
    /// 側欄的流派人物圖；新流派沒有提供時不顯示。
    art: Option<Arc<Image>>,
}

impl Accent {
    pub fn all() -> impl Iterator<Item = Self> {
        (0..schools().len()).map(Self)
    }
    pub fn key(self) -> &'static str {
        &schools()[self.0].id
    }
    pub fn label(self) -> &'static str {
        &schools()[self.0].name
    }
    pub fn tones(self) -> Tones {
        schools()[self.0].tones
    }
    pub fn icon(self) -> Arc<Image> {
        schools()[self.0].icon.clone()
    }
    pub fn art(self) -> Option<Arc<Image>> {
        schools()[self.0].art.clone()
    }
}

fn builtin_icon(id: &str) -> Option<&'static [u8]> {
    Some(match id {
        "suimeng" => include_bytes!("../assets/schools/suimeng.png"),
        "tieyi" => include_bytes!("../assets/schools/tieyi.png"),
        "xuehe" => include_bytes!("../assets/schools/xuehe.png"),
        "shenxiang" => include_bytes!("../assets/schools/shenxiang.png"),
        "suwen" => include_bytes!("../assets/schools/suwen.png"),
        "jiuling" => include_bytes!("../assets/schools/jiuling.png"),
        "longyin" => include_bytes!("../assets/schools/longyin.png"),
        "xuanji" => include_bytes!("../assets/schools/xuanji.png"),
        "chaoguang" => include_bytes!("../assets/schools/chaoguang.png"),
        "canglan" => include_bytes!("../assets/schools/canglan.png"),
        "hongyin" => include_bytes!("../assets/schools/hongyin.png"),
        _ => return None,
    })
}
/// 內建人物圖取自《逆水寒手游》官方素材，來源見 assets/art/SOURCES.md。
fn builtin_art(id: &str) -> Option<&'static [u8]> {
    Some(match id {
        "suimeng" => include_bytes!("../assets/art/suimeng.png"),
        "tieyi" => include_bytes!("../assets/art/tieyi.png"),
        "xuehe" => include_bytes!("../assets/art/xuehe.png"),
        "shenxiang" => include_bytes!("../assets/art/shenxiang.png"),
        "suwen" => include_bytes!("../assets/art/suwen.png"),
        "jiuling" => include_bytes!("../assets/art/jiuling.png"),
        "longyin" => include_bytes!("../assets/art/longyin.png"),
        "xuanji" => include_bytes!("../assets/art/xuanji.png"),
        "chaoguang" => include_bytes!("../assets/art/chaoguang.png"),
        "canglan" => include_bytes!("../assets/art/canglan.png"),
        "hongyin" => include_bytes!("../assets/art/hongyin.png"),
        _ => return None,
    })
}
fn schools() -> &'static [School] {
    SCHOOLS.get_or_init(|| parse(BUILTIN).expect("內建主題包"))
}

#[derive(Deserialize)]
struct Pack {
    format: u32,
    schools: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    id: String,
    name: String,
    dark: String,
    light: String,
    secondary: String,
    icon_png: Option<String>,
    art_png: Option<String>,
}
fn color(hex: &str) -> Result<u32> {
    ensure!(
        hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        "無效的 RGB 色碼"
    );
    Ok(u32::from_str_radix(hex, 16)?)
}
/// 解碼並檢查主題包內以 Base64 編碼的靜態 PNG。
fn png(encoded: &str, width: u32, height: u32, limit: usize) -> Result<Vec<u8>> {
    ensure!(encoded.len() <= limit, "圖片過大");
    let data = STANDARD.decode(encoded)?;
    let mut reader = png::Decoder::new(Cursor::new(&data)).read_info()?;
    let info = reader.info();
    ensure!(
        info.width == width && info.height == height && info.animation_control.is_none(),
        "圖片需為 {width}×{height} 靜態 PNG"
    );
    reader.next_frame(&mut vec![
        0;
        reader.output_buffer_size().context("圖片過大")?
    ])?;
    reader.finish()?;
    Ok(data)
}
fn parse(bytes: &[u8]) -> Result<Vec<School>> {
    let pack: Pack = serde_json::from_slice(bytes)?;
    ensure!(
        pack.format == 1 && (1..=64).contains(&pack.schools.len()),
        "不支援的主題包"
    );
    ensure!(pack.schools[0].id == "suimeng", "第一個流派需為預設的碎夢");
    let mut result: Vec<School> = Vec::new();
    for e in pack.schools {
        ensure!(
            (1..=32).contains(&e.id.len())
                && e.id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && !result.iter().any(|s| s.id == e.id),
            "無效或重複的流派 ID"
        );
        ensure!(
            !e.name.trim().is_empty()
                && e.name.chars().count() <= 24
                && !e.name.chars().any(char::is_control),
            "無效的流派名稱"
        );
        let tones = Tones {
            dark: color(&e.dark)?,
            light: color(&e.light)?,
            secondary: color(&e.secondary)?,
        };
        let icon = match e.icon_png {
            None => builtin_icon(&e.id).context("新流派缺少圖示")?.to_vec(),
            Some(encoded) => png(&encoded, 256, 256, 512 * 1024).context("流派圖示")?,
        };
        let art = match e.art_png {
            None => builtin_art(&e.id).map(<[u8]>::to_vec),
            Some(encoded) => Some(png(&encoded, 360, 480, 1024 * 1024).context("流派人物圖")?),
        };
        result.push(School {
            id: e.id,
            name: e.name,
            tones,
            icon: Arc::new(Image::from_bytes(ImageFormat::Png, icon)),
            art: art.map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png))),
        });
    }
    Ok(result)
}
fn read_pack(input: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= LIMIT, "主題包超過 8 MiB");
    Ok(bytes)
}

pub fn load(path: &Path) -> Result<()> {
    let file = match File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    let _ = SCHOOLS.set(parse(&read_pack(file)?)?);
    Ok(())
}

pub fn download(path: &Path) -> Result<&'static str> {
    let response = crate::updater::http_agent().get(URL).call()?;
    ensure!(response.status().is_success(), "HTTP {}", response.status());
    install(path, &read_pack(response.into_body().into_reader())?)
}

fn install(path: &Path, bytes: &[u8]) -> Result<&'static str> {
    parse(bytes)?;
    if File::open(path)
        .ok()
        .and_then(|f| read_pack(f).ok())
        .as_deref()
        == Some(bytes)
    {
        return Ok("主題包已是最新版本，重新啟動後可使用已下載的主題");
    }
    crate::storage::replace(path, bytes)?;
    Ok("主題包已更新，請從系統匣結束工具箱後重新開啟")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn install_new_school_and_preserve_pack_after_invalid_update() {
        let mut pack: serde_json::Value = serde_json::from_slice(BUILTIN).expect("內建主題包");
        let list = pack["schools"].as_array_mut().expect("流派清單");
        let mut entry = list[0].clone();
        entry["id"] = "test-school".into();
        entry["icon_png"] = STANDARD
            .encode(builtin_icon("suwen").expect("內建圖示"))
            .into();
        list.push(entry);
        let bytes = serde_json::to_vec(&pack).expect("序列化");
        let schools = parse(&bytes).expect("主題包應可解析");
        assert_eq!(schools.last().expect("新流派").id, "test-school");
        let dir = tempfile::tempdir().expect("測試目錄");
        let path = dir.path().join("schools.json");
        install(&path, &bytes).expect("安裝主題包");
        pack["schools"][11]["icon_png"] = "AAAA".into();
        assert!(install(&path, &serde_json::to_vec(&pack).expect("序列化")).is_err());
        assert_eq!(std::fs::read(&path).expect("讀取主題包"), bytes);
    }

    #[test]
    fn every_builtin_school_has_valid_art() {
        for accent in Accent::all() {
            let art = builtin_art(accent.key()).expect("內建人物圖");
            png(&STANDARD.encode(art), 360, 480, usize::MAX).expect("人物圖需為 360×480 PNG");
            assert!(accent.art().is_some());
        }
    }
}
