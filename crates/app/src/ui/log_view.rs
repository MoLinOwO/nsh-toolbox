//! 紀錄頁：時間欄固定寬度、內容對齊；錯誤與提醒用色條、標籤、顏色與字重強調。
use super::{Dashboard, card};
use crate::{runtime::Model, theme::Palette};
use gpui_kit::{Div, FontWeight, Role, Stateful, div, prelude::*, px, rgba};

/// 時間欄寬度：等寬字型的「MM-DD HH:MM:SS」加一點餘裕。
const TIME_WIDTH: f32 = 108.;
/// 子項目（內容前多出的空白）每個空白縮排的寬度。
const INDENT_STEP: f32 = 6.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    Info,
    Warn,
    Error,
}

/// 一行紀錄拆成時間、縮排與內容。
pub(super) struct Entry<'a> {
    pub time: &'a str,
    pub indent: usize,
    pub text: &'a str,
    pub level: Level,
}

/// 「MM-DD HH:MM:SS」的長度（位元組）。
const STAMP: usize = 14;

fn is_stamp(head: &[u8]) -> bool {
    head.len() == STAMP
        && head.iter().enumerate().all(|(i, b)| match i {
            2 => *b == b'-',
            5 => *b == b' ',
            8 | 11 => *b == b':',
            _ => b.is_ascii_digit(),
        })
}

const ERROR_WORDS: [&str; 5] = ["失敗", "錯誤", "異常", "拒絕", "逾時"];
const ENGLISH_ERROR_WORDS: [&str; 3] = ["error", "failed", "timed out"];
const WARN_WORDS: [&str; 5] = ["需要重新綁定", "需要登入", "已失效", "已過期", "無法"];

fn level(text: &str) -> Level {
    let lower = text.to_lowercase();
    if ERROR_WORDS.iter().any(|word| text.contains(word))
        || ENGLISH_ERROR_WORDS.iter().any(|word| lower.contains(word))
    {
        Level::Error
    } else if WARN_WORDS.iter().any(|word| text.contains(word)) {
        Level::Warn
    } else {
        Level::Info
    }
}

/// 紀錄行的格式是「MM-DD HH:MM:SS」、兩個空白、內容（見 Runtime::line）；
/// 內容前多出的空白是子項目的縮排，例如「  已完成並確認：…」。
pub(super) fn parse(line: &str) -> Entry<'_> {
    let (time, body) = match line.as_bytes().get(..STAMP) {
        Some(head) if is_stamp(head) => {
            let (time, rest) = line.split_at(STAMP);
            (time, rest.strip_prefix("  ").unwrap_or(rest))
        }
        _ => ("", line),
    };
    let text = body.trim_start_matches(' ');
    let text_end = text.trim_end();
    Entry {
        time,
        indent: body.len() - text.len(),
        text: text_end,
        level: level(text_end),
    }
}

fn row(p: &Palette, ix: usize, entry: &Entry<'_>) -> Stateful<Div> {
    let (color, tag) = match entry.level {
        Level::Error => (p.danger, Some("錯誤")),
        Level::Warn => (p.warn, Some("注意")),
        Level::Info => (p.text, None),
    };
    let label = match tag {
        Some(tag) => format!("{tag}：{} {}", entry.time, entry.text),
        None => format!("{} {}", entry.time, entry.text),
    };
    let emphasized = entry.level != Level::Info;
    div()
        .id(("log-line", ix))
        .role(Role::ListItem)
        .aria_label(label)
        .flex()
        .items_start()
        .gap_3()
        .py_1()
        .pr_2()
        .border_b_1()
        .border_color(p.border)
        .when(entry.level == Level::Error, |d| d.bg(p.danger_soft))
        // 左側色條與標籤文字一起標示等級，不只靠顏色。
        .child(
            div()
                .w(px(3.))
                .flex_shrink_0()
                .self_stretch()
                .rounded_full()
                .bg(if emphasized { color } else { rgba(0) }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .flex_shrink_0()
                .gap_0p5()
                .w(px(TIME_WIDTH))
                .child(
                    div()
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(p.muted)
                        .child(entry.time.to_owned()),
                )
                .children(tag.map(|tag| {
                    div()
                        .px_1p5()
                        .rounded_full()
                        .border_1()
                        .border_color(color)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color)
                        .child(tag)
                })),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pl(px(entry.indent as f32 * INDENT_STEP))
                .text_sm()
                .when(emphasized, |d| d.text_color(color))
                .when(entry.level == Level::Error, |d| {
                    d.font_weight(FontWeight::MEDIUM)
                })
                .child(entry.text.to_owned()),
        )
}

impl Dashboard {
    pub(super) fn log(m: &Model, p: &Palette) -> Div {
        card(p, "執行紀錄（最新在上）").map(|d| {
            if m.lines.is_empty() {
                d.child(div().text_sm().text_color(p.muted).child("尚無紀錄"))
            } else {
                d.child(
                    div()
                        .id("log-list")
                        .accessibility_id("log-list")
                        .role(Role::List)
                        .aria_label("執行紀錄")
                        .flex()
                        .flex_col()
                        .children(
                            m.lines
                                .iter()
                                .rev()
                                .enumerate()
                                .map(|(ix, line)| row(p, ix, &parse(line))),
                        ),
                )
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_indent_and_text_are_split() {
        let entry = parse("12-10 02:44:36  會員中心：開始執行");
        assert_eq!(
            (entry.time, entry.indent, entry.text),
            ("12-10 02:44:36", 0, "會員中心：開始執行")
        );
        let entry = parse("12-10 02:44:36    已完成並確認：每日簽到");
        assert_eq!(
            (entry.time, entry.indent, entry.text),
            ("12-10 02:44:36", 2, "已完成並確認：每日簽到"),
            "子項目的縮排保留下來，讓內容欄對齊"
        );
    }

    #[test]
    fn lines_without_a_timestamp_keep_their_text() {
        let entry = parse("  舊格式的一行");
        assert_eq!(
            (entry.time, entry.indent, entry.text),
            ("", 2, "舊格式的一行")
        );
        let entry = parse("99-99 xx:yy:zz  不是時間戳");
        assert_eq!(entry.time, "");
        assert_eq!(entry.text, "99-99 xx:yy:zz  不是時間戳");
        // 第 14 個位元組落在多位元組字元中間也不能出錯。
        let entry = parse("一二三四五六七八九十");
        assert_eq!((entry.time, entry.text), ("", "一二三四五六七八九十"));
        assert_eq!(parse("").text, "");
    }

    #[test]
    fn failures_are_errors_and_rebinding_is_a_warning() {
        for line in [
            "12-10 00:10:05  會員中心：失敗：HTTP 500",
            "12-10 00:10:05  更新失敗：無法連線",
            "12-10 00:10:05  Discord：登入失敗：逾時",
            "12-10 00:10:05  讀取兌換碼失敗：網路中斷",
            "12-10 00:10:05  request failed: timed out",
        ] {
            assert_eq!(parse(line).level, Level::Error, "{line}");
        }
        for line in [
            "12-10 00:10:05  會員中心：需要重新綁定：憑證過期",
            "12-10 00:10:05  會員中心：登入已失效，重新簽發",
        ] {
            assert_eq!(parse(line).level, Level::Warn, "{line}");
        }
        for line in [
            "12-10 00:10:05  會員中心：開始執行",
            "12-10 00:10:05  會員中心：今日已完成",
            "12-10 00:10:05    已完成並確認：每日簽到",
            "12-10 00:10:05  粉專兌換碼：ABCD，可用到 23:59",
        ] {
            assert_eq!(parse(line).level, Level::Info, "{line}");
        }
    }
}
