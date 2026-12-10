//! 只保存目前角色的會員名片；識別資料與內容一起原子取代。
use crate::storage;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, FixedOffset};
use gpui_kit::{Image, ImageFormat};
use nsh_benefits_core::{
    Client, Error, Site, Store,
    member::{self, MemberProfile},
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
    sync::Arc,
    time::Duration,
};

#[derive(Serialize, Deserialize)]
pub(crate) struct Cache {
    uid: String,
    server_id: String,
    pub updated: DateTime<FixedOffset>,
    pub profile: MemberProfile,
    #[serde(default)]
    pub avatar_png: Option<String>,
}

impl Cache {
    pub fn image(&self) -> Option<Arc<Image>> {
        let bytes = STANDARD.decode(self.avatar_png.as_ref()?).ok()?;
        Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
    }
    pub fn save(&self, state: &Path) -> Result<()> {
        storage::replace(
            &state.with_file_name("member-card.json"),
            &serde_json::to_vec(self)?,
        )
    }
}

pub fn clear(state: &Path) -> Result<()> {
    match fs::remove_file(state.with_file_name("member-card.json")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => Ok(other?),
    }
}

pub fn load(state: &Path, key: Option<(&str, &str)>) -> (Option<Cache>, String) {
    let cache: Option<Cache> = match storage::read(&state.with_file_name("member-card.json")) {
        Ok(cache) => cache,
        Err(_) => return (None, "名片快取無法讀取，將重新下載".into()),
    };
    match cache {
        Some(c)
            if Some((c.uid.as_str(), c.server_id.as_str())) == key
                && c.profile.role_id.as_deref().is_none_or(|id| id == c.uid) =>
        {
            (Some(c), String::new())
        }
        Some(_) => (
            None,
            clear(state)
                .err()
                .map_or_else(String::new, |e| format!("無法清除舊名片：{e}")),
        ),
        None => (None, String::new()),
    }
}

pub fn fetch(
    client: &Client,
    path: &Path,
    key: Option<(&str, &str)>,
) -> nsh_benefits_core::Result<Cache> {
    let store = Store::load(path)?;
    let (uid, server_id) = key.ok_or_else(|| Error::NeedsBinding("請先綁定角色".into()))?;
    let session = store
        .get(Site::Vip)
        .filter(|s| {
            s.role_id.as_deref() == Some(uid)
                && s.server_id.as_deref() == Some(server_id)
                && !s.account_token.is_empty()
        })
        .ok_or_else(|| Error::NeedsBinding("請重新綁定會員中心".into()))?;
    let profile = member::fetch(client, session)?;
    if profile.role_id.as_deref().is_some_and(|id| id != uid) {
        return Err(Error::stop("會員名片的角色與目前綁定不符"));
    }
    let avatar_png = profile
        .avatar
        .as_deref()
        .and_then(|url| thumbnail(url).ok());
    Ok(Cache {
        uid: uid.to_owned(),
        server_id: server_id.to_owned(),
        updated: client.now(),
        profile,
        avatar_png,
    })
}

fn thumbnail(url: &str) -> Result<String> {
    // 只從官方圖片網域匿名讀取，不附活動憑證或跟隨外站重新導向。
    let url: ureq::http::Uri = url.parse()?;
    let host = url.host().context("缺少頭像網域")?.to_ascii_lowercase();
    let official = [
        "swordofjustice.com",
        "easebar.com",
        "netease.com",
        "163.com",
        "nosdn.127.net",
    ];
    ensure!(
        url.scheme_str() == Some("https")
            && official
                .iter()
                .any(|domain| host == *domain || host.ends_with(&format!(".{domain}"))),
        "非官方頭像網址"
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let response = agent.get(url.to_string()).call()?;
    ensure!(response.status().is_success(), "頭像未載入");
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(2_000_001)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 2_000_000, "頭像過大");
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode()?.thumbnail(160, 160);
    let mut png = Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png)?;
    Ok(STANDARD.encode(png.into_inner()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_card_follows_the_role_and_server_even_offline() {
        let temp = tempfile::tempdir().expect("測試目錄");
        let path = temp.path().join("state.json");
        let cache = Cache {
            uid: "100".into(),
            server_id: "s1".into(),
            updated: Client::live().now(),
            profile: MemberProfile {
                role_id: Some("100".into()),
                ..MemberProfile::default()
            },
            avatar_png: None,
        };
        cache.save(&path).expect("快取");
        assert!(load(&path, Some(("100", "s1"))).0.is_some());
        assert!(load(&path, Some(("100", "s2"))).0.is_none());
        assert!(!path.with_file_name("member-card.json").exists());
        cache.save(&path).expect("快取");
        assert!(load(&path, None).0.is_none());
    }

    #[test]
    #[ignore = "使用目前已綁定帳號，向台服會員中心做唯讀驗證"]
    fn current_member_card_read_only() {
        let path = nsh_benefits_core::default_store_path();
        let store = Store::load(&path).expect("現存登入檔");
        let session = store.get(Site::Vip).expect("已綁定會員中心");
        let key = session.role_id.as_deref().zip(session.server_id.as_deref());
        let cache = fetch(&Client::live(), &path, key).expect("讀取當前角色名片");
        assert!(cache.profile.role_name.is_some());
        assert!(
            cache
                .profile
                .role_id
                .as_deref()
                .is_none_or(|id| Some(id) == session.role_id.as_deref())
        );
        println!(
            "角色名片唯讀驗證：流派={}、頭像={}、名片明細 {} 欄、福利 {} 欄、攜友 {} 欄",
            cache.profile.school.is_some(),
            cache.image().is_some(),
            cache.profile.details.len(),
            cache.profile.benefits.len(),
            cache.profile.friends.len()
        );
    }
}
