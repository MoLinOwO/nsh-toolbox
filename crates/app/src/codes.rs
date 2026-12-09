//! 從官方粉專的 RSS 找出〈週三小確幸〉公布的遊戲兌換碼。兌換要在遊戲內輸入，這裡只負責顯示。
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, TimeDelta};
use nsh_benefits_core::taipei;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::Duration;

/// 官方粉專動態的 RSS（rss.app 轉出的第三方來源）。
// ponytail: 依賴第三方 RSS 轉換服務；失效時改成其他來源或手動貼碼。
pub(crate) const FEED: &str = "https://rss.app/feeds/a72CKCXarOVWVkxW.xml";
/// 儲值中心；綁鑿禮包每週三 08:00 至週六 04:59 販售。
pub(crate) const TOPUP: &str = "https://pay.envoygames.tw/nsh/topup";
const MAX_FEED: u64 = 4 * 1024 * 1024;
/// 週三 12:00 起，每隔這麼久讀一次 RSS，直到讀到當週新碼。
pub(crate) const POLL_MINUTES: i64 = 5;
/// 週三公布後最多偵測多久：兌換碼當天 23:59 就過期，偵測到週三結束為止。
const POLL_HOURS: i64 = 12;

/// 一組兌換碼。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Code {
    pub code: String,
    /// 使用期限（台北時間）；貼文沒寫時為 `None`。
    pub expires: Option<DateTime<FixedOffset>>,
    pub posted: DateTime<FixedOffset>,
    pub link: String,
}

impl Code {
    pub fn is_valid(&self, now: DateTime<FixedOffset>) -> bool {
        now < self.deadline()
    }

    /// 失效時間：兌換碼只在公布的週三當天有效，最晚到當天結束（隔天 00:00）；
    /// 貼文寫的期限更早時以貼文為準。
    pub fn deadline(&self) -> DateTime<FixedOffset> {
        let day_end = (self.posted.with_timezone(&taipei()).date_naive() + TimeDelta::days(1))
            .and_hms_opt(0, 0, 0)
            .and_then(|t| t.and_local_timezone(taipei()).single())
            .expect("台北時間沒有夏令時間，午夜一定存在");
        self.expires.map_or(day_end, |expires| expires.min(day_end))
    }

    /// 給人看的最後可用時間：「隔天 00:00」顯示成「當天 23:59」。
    pub fn last_minute(&self) -> String {
        (self.deadline() - TimeDelta::minutes(1))
            .format("%m-%d %H:%M")
            .to_string()
    }
}

/// 下次讀取 RSS 的時間（台北）。
///
/// 每週三 12:00 起每 [`POLL_MINUTES`] 分鐘一次，只為了更新兌換碼：讀到當週貼文的碼就停止，
/// 到週三 23:59 仍沒有（碼已無法使用）也停止，等到下週三 12:00。
pub(crate) fn next_check(
    now: DateTime<FixedOffset>,
    latest: Option<&Code>,
) -> DateTime<FixedOffset> {
    let now = now.with_timezone(&taipei());
    let back = i64::from(now.weekday().num_days_from_monday()) - 2;
    let noon = (now.date_naive() - TimeDelta::days(back))
        .and_hms_opt(12, 0, 0)
        .and_then(|t| t.and_local_timezone(taipei()).single())
        .expect("台北時間沒有夏令時間，週三 12:00 一定存在");
    if now < noon {
        return noon;
    }
    // 貼文約在 12:00 發出，留一點誤差。
    let found = latest.is_some_and(|code| code.posted >= noon - TimeDelta::minutes(30));
    if found || now >= noon + TimeDelta::hours(POLL_HOURS) {
        noon + TimeDelta::days(7)
    } else {
        now + TimeDelta::minutes(POLL_MINUTES)
    }
}

/// 下載 RSS 並回傳最新一則貼文裡的兌換碼。
pub(crate) fn fetch() -> Result<Option<Code>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let response = agent.get(FEED).call().context("無法讀取兌換碼 RSS")?;
    ensure!(
        response.status().is_success(),
        "RSS 回應 HTTP {}",
        response.status()
    );
    let mut body = String::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_FEED)
        .read_to_string(&mut body)
        .context("RSS 內容不是 UTF-8")?;
    Ok(latest(&body))
}

fn tag<'a>(item: &'a str, name: &str) -> Option<&'a str> {
    let start = item.find(&format!("<{name}>"))? + name.len() + 2;
    let end = start + item[start..].find(&format!("</{name}>"))?;
    let text = &item[start..end];
    Some(
        text.strip_prefix("<![CDATA[")
            .and_then(|t| t.strip_suffix("]]>"))
            .unwrap_or(text),
    )
}

/// 去掉 HTML 標籤並還原常見實體。
fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// 「兌換碼」後面冒號之後的英數字串。
fn find_code(text: &str) -> Option<String> {
    text.match_indices("兌換碼").find_map(|(at, word)| {
        let rest = &text[at + word.len()..];
        // 標題與冒號之間可能夾著表情符號，例如「本週專屬兌換碼🎁：」。
        let colon = rest
            .char_indices()
            .take(4)
            .find(|(_, c)| matches!(c, '：' | ':'))?
            .0;
        let code: String = rest[colon..]
            .chars()
            .skip(1)
            .skip_while(|c| c.is_whitespace())
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let mixed = code.chars().any(|c| c.is_ascii_alphabetic())
            && code.chars().any(|c| c.is_ascii_digit());
        ((8..=24).contains(&code.len()) && mixed).then_some(code)
    })
}

/// 「使用期限至 2026 年 12 月 10 日 0:00」的時間（台北）。
fn find_expiry(text: &str) -> Option<DateTime<FixedOffset>> {
    let at = text.find("使用期限")?;
    let numbers: Vec<u32> = text[at..]
        .chars()
        .take(40)
        .collect::<String>()
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .take(5)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let [year, month, day, hour, minute] = numbers[..] else {
        return None;
    };
    NaiveDate::from_ymd_opt(i32::try_from(year).ok()?, month, day)?
        .and_hms_opt(hour, minute, 0)?
        .and_local_timezone(taipei())
        .single()
}

/// 最新一則含兌換碼的貼文。
pub(crate) fn latest(feed: &str) -> Option<Code> {
    feed.split("<item>")
        .skip(1)
        .filter_map(|item| {
            let text = plain(tag(item, "description").or_else(|| tag(item, "title"))?);
            Some(Code {
                code: find_code(&text)?,
                expires: find_expiry(&text),
                posted: DateTime::parse_from_rfc2822(tag(item, "pubDate")?.trim())
                    .ok()?
                    .with_timezone(&taipei()),
                link: tag(item, "link").unwrap_or_default().trim().to_owned(),
            })
        })
        .max_by_key(|code| code.posted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(date: &str, body: &str) -> String {
        format!(
            "<item><title><![CDATA[標題]]></title><description><![CDATA[<div>{body}</div>]]></description>\
             <link>https://m.facebook.com/JusticeHMT/posts/{date}</link><pubDate>{date}</pubDate></item>"
        )
    }

    #[test]
    fn picks_the_newest_code_and_its_expiry() {
        let feed = format!(
            "<rss><channel>{}{}{}</channel></rss>",
            item(
                "Wed, 09 Dec 2026 04:00:03 GMT",
                "【好禮兌換碼】🎁<br> 本週兌換碼：xq4t0mQP5UDx<br> 遊戲中點擊右上角選單<br> \
                 *兌換碼使用期限至 2026 年 12 月 10 日 0:00，記得把握時間兌換！"
            ),
            item(
                "Tue, 08 Dec 2026 10:00:06 GMT",
                "沒有兌換碼的貼文 &amp; 活動"
            ),
            item(
                "Wed, 25 Nov 2026 04:00:04 GMT",
                "本週專屬兌換碼🎁：xqf3ffvB18Sx 限時限量 *兌換碼使用期限為 2026 年 11 月 26 日 0:00"
            ),
        );
        let code = latest(&feed).expect("應找到兌換碼");
        assert_eq!(code.code, "xq4t0mQP5UDx");
        let expires = code.expires.expect("應有期限");
        assert_eq!(
            expires.format("%Y-%m-%d %H:%M").to_string(),
            "2026-12-10 00:00"
        );
        assert!(code.link.ends_with("GMT"));
        assert!(code.is_valid(expires - chrono::TimeDelta::minutes(1)));
        assert!(!code.is_valid(expires));
        assert_eq!(code.last_minute(), "12-09 23:59");
        let undated = Code {
            expires: None,
            ..code.clone()
        };
        assert_eq!(undated.deadline(), expires, "沒寫期限時當天 23:59 過期");
        let later = Code {
            expires: Some(expires + TimeDelta::days(3)),
            ..code
        };
        assert_eq!(later.deadline(), expires, "只在公布當天有效");
    }

    #[test]
    fn emoji_before_colon_and_posts_without_codes() {
        assert_eq!(
            find_code("本週專屬兌換碼🎁：xqf3ffvB18Sx 限時").as_deref(),
            Some("xqf3ffvB18Sx")
        );
        assert_eq!(find_code("輸入兌換碼即可兌換成功！"), None);
        assert_eq!(find_code("兌換碼：活動"), None, "不是英數字的不算");
        assert!(latest("<rss><item><title>一般貼文</title></item></rss>").is_none());
    }

    #[test]
    fn polls_from_wednesday_noon_until_this_weeks_code_appears() {
        let at = |s: &str| DateTime::parse_from_rfc3339(s).expect("測試時間");
        let wed_noon = at("2026-12-16T12:00:00+08:00");
        let code = |posted: &str| Code {
            code: "abc12345".into(),
            expires: None,
            posted: at(posted),
            link: String::new(),
        };
        let last_week = code("2026-12-09T12:00:03+08:00");
        // 週一、週三上午都等到週三 12:00。
        assert_eq!(
            next_check(at("2026-12-14T09:00:00+08:00"), Some(&last_week)),
            wed_noon
        );
        assert_eq!(
            next_check(at("2026-12-16T11:59:00+08:00"), Some(&last_week)),
            wed_noon
        );
        // 週三 12:00 後只有上週的碼：每 5 分鐘再讀。
        let now = at("2026-12-16T12:10:00+08:00");
        assert_eq!(
            next_check(now, Some(&last_week)),
            now + TimeDelta::minutes(POLL_MINUTES)
        );
        assert_eq!(
            next_check(now, None),
            now + TimeDelta::minutes(POLL_MINUTES)
        );
        // 讀到本週的碼就停止；到週三結束仍沒有也停止，等下週三。
        let next_week = wed_noon + TimeDelta::days(7);
        assert_eq!(
            next_check(now, Some(&code("2026-12-16T12:00:05+08:00"))),
            next_week
        );
        let late = at("2026-12-16T23:55:00+08:00");
        assert_eq!(
            next_check(late, Some(&last_week)),
            late + TimeDelta::minutes(POLL_MINUTES)
        );
        assert_eq!(
            next_check(at("2026-12-17T00:00:00+08:00"), Some(&last_week)),
            next_week
        );
        // 週六讀到的仍是本週的碼。
        assert_eq!(
            next_check(
                at("2026-12-19T10:00:00+08:00"),
                Some(&code("2026-12-16T12:00:05+08:00"))
            ),
            next_week
        );
    }
}
