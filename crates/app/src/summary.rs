//! 把每日流程的領獎結果整理成首頁「今日進度」的幾行摘要。
use nsh_benefits_core::Site;
use nsh_benefits_core::benefits::{ItemStatus, RunReport};
use nsh_benefits_core::lottery::Status;
use serde::{Deserialize, Serialize};

/// 摘要的語氣，決定顯示顏色。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Tone {
    Good,
    Neutral,
    Warn,
}

/// 一行摘要。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Summary {
    pub title: String,
    pub detail: String,
    pub tone: Tone,
}

pub(crate) fn from_report(report: &RunReport) -> Vec<Summary> {
    report
        .sites
        .iter()
        .flat_map(|site| {
            let statuses: Vec<ItemStatus> = site.items.iter().map(|item| item.status).collect();
            summarize(site.site, &statuses, site.lottery)
        })
        .collect()
}

fn short_name(site: Site) -> &'static str {
    match site {
        Site::Vip => "會員中心",
        Site::Official => "週三小確幸",
        Site::Anniversary2026 => "二週年活動",
    }
}

/// 單一站點的摘要；二週年另加一行抽獎結果。
fn summarize(site: Site, statuses: &[ItemStatus], lottery: Option<Status>) -> Vec<Summary> {
    let count = |wanted: ItemStatus| statuses.iter().filter(|s| **s == wanted).count();
    let (claimed, completed, available, locked) = (
        count(ItemStatus::Claimed),
        count(ItemStatus::Completed),
        count(ItemStatus::Available),
        count(ItemStatus::Locked),
    );
    let detail = if site == Site::Official {
        statuses
            .first()
            .map_or_else(|| "沒有簽到資料".to_owned(), |s| format!("今日簽到：{s}"))
    } else {
        let parts: Vec<String> = [
            (claimed, "本次領取"),
            (completed, "已完成"),
            (available, "待領取"),
            (locked, "未達條件"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, label)| format!("{label} {n} 項"))
        .collect();
        if parts.is_empty() {
            "沒有可處理的項目".to_owned()
        } else {
            parts.join("・")
        }
    };
    let tone = if available > 0 {
        Tone::Warn
    } else if claimed + completed > 0 {
        Tone::Good
    } else {
        Tone::Neutral
    };
    let mut rows = vec![Summary {
        title: short_name(site).to_owned(),
        detail,
        tone,
    }];
    if let Some(status) = lottery {
        let tone = match status {
            Status::Confirmed { .. } | Status::AlreadyParticipated { .. } => Tone::Good,
            Status::NotStarted | Status::Ended => Tone::Neutral,
            _ => Tone::Warn,
        };
        rows.push(Summary {
            title: "每日抽獎".to_owned(),
            detail: status.to_string(),
            tone,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_omit_zero_and_pending_items_warn() {
        use ItemStatus::*;
        let rows = summarize(Site::Vip, &[Completed, Completed, Locked, Ended], None);
        assert_eq!(rows[0].detail, "已完成 2 項・未達條件 1 項");
        assert_eq!(rows[0].tone, Tone::Good);
        let rows = summarize(Site::Vip, &[Available, Claimed], None);
        assert_eq!(rows[0].tone, Tone::Warn, "還有待領取就提醒");
    }

    #[test]
    fn official_and_lottery_rows() {
        let rows = summarize(Site::Official, &[ItemStatus::Claimed], None);
        assert_eq!(rows[0].detail, "今日簽到：本次完成");
        let rows = summarize(
            Site::Anniversary2026,
            &[],
            Some(Status::Confirmed { tickets: 3 }),
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].detail, "已確認今日投入 3 張");
        assert_eq!(rows[1].tone, Tone::Good);
        let rows = summarize(
            Site::Anniversary2026,
            &[],
            Some(Status::InsufficientTickets { tickets: 3 }),
        );
        assert_eq!(rows[1].tone, Tone::Warn);
    }
}
