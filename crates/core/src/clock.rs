//! 台北時間時鐘；測試可替換成固定時間。

use std::fmt;

use chrono::{DateTime, FixedOffset, Utc};

/// 提供目前時間的來源。
pub trait Clock: Send + Sync + fmt::Debug {
    /// 目前時間（台北時區）。
    fn now(&self) -> DateTime<FixedOffset>;
}

/// 系統時鐘。
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<FixedOffset> {
        Utc::now().with_timezone(&taipei())
    }
}

/// 台北時區（UTC+8）。
pub fn taipei() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).expect("UTC+8 is a valid offset")
}

/// 解析含時區的 RFC 3339 時間，官方回應最多 9 位小數。
pub fn parse_time(value: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(value).ok()
}

/// 解析程式內寫死的期限字串。
pub(crate) fn fixed(value: &str) -> DateTime<FixedOffset> {
    parse_time(value).unwrap_or_else(|| panic!("invalid built-in time {value:?}"))
}

#[cfg(test)]
pub(crate) use test_clock::TestClock;

#[cfg(test)]
mod test_clock {
    use std::sync::Mutex;

    use chrono::{DateTime, FixedOffset};

    use super::{Clock, fixed};

    /// 可手動調整的測試時鐘。
    #[derive(Debug)]
    pub(crate) struct TestClock(Mutex<DateTime<FixedOffset>>);

    impl TestClock {
        pub(crate) fn at(value: &str) -> Self {
            Self(Mutex::new(fixed(value)))
        }

        pub(crate) fn set(&self, value: &str) {
            *self.0.lock().expect("test clock lock") = fixed(value);
        }
    }

    impl Clock for TestClock {
        fn now(&self) -> DateTime<FixedOffset> {
            *self.0.lock().expect("test clock lock")
        }
    }
}
