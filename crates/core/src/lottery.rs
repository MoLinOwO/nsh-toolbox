//! 二週年每日抽獎的資格檢查、投入與結果確認。

use std::fmt;

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_json::{Map, Value, json};

use crate::benefits::{Mode, post_once};
use crate::clock::{fixed, parse_time, taipei};
use crate::{Client, Error, Result, Session, Site};

const SITE: Site = Site::Anniversary2026;
const START: &str = "2026-11-11T08:00:00+08:00";
const END: &str = "2027-01-02T00:00:00+08:00";
const STATUS_PATH: &str = "/ccc-lottery/get/status";
const SUBMIT_PATH: &str = "/ccc-lottery/bet/submit";
/// 官方每天最多可投入的張數，也是預設投入張數。
pub const MAX_TICKETS: u64 = 5;

/// 二週年每日抽獎的查詢或投入結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Status {
    /// 抽獎活動尚未開始。
    NotStarted,
    /// 抽獎活動已結束。
    Ended,
    /// 今日已過投入期限。
    Closed,
    /// 需先手動完成手機綁定。
    PhoneRequired,
    /// 可用券少於設定的投入張數。
    InsufficientTickets {
        /// 設定的投入張數。
        tickets: u64,
    },
    /// 網站目前不允許投入。
    Blocked,
    /// 查詢時符合投入設定張數的條件。
    Available {
        /// 設定的投入張數。
        tickets: u64,
    },
    /// 今天已有投入紀錄。
    AlreadyParticipated {
        /// 今日已投入張數。
        ticket_count: u64,
    },
    /// 本次已確認投入設定的張數。
    Confirmed {
        /// 本次投入張數。
        tickets: u64,
    },
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotStarted => f.write_str("尚未開始"),
            Self::Ended => f.write_str("活動抽獎已結束"),
            Self::Closed => f.write_str("今日已截止"),
            Self::PhoneRequired => f.write_str("需先手動完成手機綁定"),
            Self::InsufficientTickets { tickets } => write!(f, "券數不足 {tickets} 張，跳過"),
            Self::Blocked => f.write_str("網站目前不允許投入，跳過"),
            Self::Available { tickets } => write!(f, "可投入 {tickets} 張（只查詢）"),
            Self::AlreadyParticipated { ticket_count } => {
                write!(f, "今天已投入 {ticket_count} 張，不追加投入")
            }
            Self::Confirmed { tickets } => write!(f, "已確認今日投入 {tickets} 張"),
        }
    }
}

pub(crate) enum Plan {
    OutsideWindow(Status),
    Round(Round),
}

pub(crate) struct Round {
    day: NaiveDate,
    cutoff: DateTime<FixedOffset>,
    bet_day: String,
    status: Status,
}

fn plan(data: &Map<String, Value>, now: DateTime<FixedOffset>, tickets: u64) -> Result<Round> {
    let integer = |key| {
        data.get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| Error::stop(format!("每日抽獎 {key} 格式改變，停止投入")))
    };
    let bet_id = integer("bet_id")?;
    let ticket_count = integer("ticket_count")?;
    let score = integer("score")?;
    let button = integer("button_status")?;
    let unknown = || Error::stop("每日抽獎狀態未知，停止投入");
    let flag = |key| data.get(key).and_then(Value::as_bool).ok_or_else(unknown);
    let can_bet = flag("can_bet")?;
    let phone_bound = flag("phone_bound")?;
    if !(1..=5).contains(&button)
        || integer("max_tickets")? != MAX_TICKETS
        || ticket_count > MAX_TICKETS
    {
        return Err(unknown());
    }

    let bad_date = || Error::stop("每日抽獎日期或截止時間格式改變，停止投入");
    let day_text = data
        .get("display_date")
        .and_then(Value::as_str)
        .ok_or_else(bad_date)?;
    let local_cutoff = parse_time(&format!("{day_text}T16:00:00+08:00")).ok_or_else(bad_date)?;
    let day = local_cutoff.date_naive();
    let iso_day = day.format("%Y-%m-%d").to_string();
    let time = |key| {
        data.get(key)
            .and_then(Value::as_str)
            .and_then(parse_time)
            .map(|time| time.with_timezone(&taipei()))
            .filter(|time| time.date_naive() == day)
            .ok_or_else(bad_date)
    };
    if day_text != iso_day {
        return Err(bad_date());
    }
    let server_time = time("server_time")?;
    let cutoff = time("bet_deadline")?.min(local_cutoff);
    if now.with_timezone(&taipei()).date_naive() != day {
        return Err(Error::stop("每日抽獎日期與本機台北日期不同，請重新查詢"));
    }

    // ponytail: 投入張數由使用者設定 1～5 張，上限對應官方 max_tickets=5。官方若調整張數或日期契約，先核對前端再更新。
    let bet_day = match data.get("bet_day") {
        None | Some(Value::Null) => "",
        Some(Value::String(text))
            if text.is_empty() || *text == iso_day || *text == day.format("%Y%m%d").to_string() =>
        {
            text
        }
        _ => return Err(Error::stop("每日抽獎 bet_day 不是今天，停止投入")),
    };

    if (bet_id == 0) != (ticket_count == 0) || (button == 3 && bet_id == 0) {
        return Err(Error::stop("每日抽獎投入紀錄不一致，停止操作"));
    }
    let status = if bet_id != 0 {
        if can_bet || !matches!(button, 3..=5) {
            return Err(Error::stop("每日抽獎已投入狀態不一致，停止操作"));
        }
        Status::AlreadyParticipated { ticket_count }
    } else if now.max(server_time) >= cutoff || matches!(button, 4 | 5) {
        Status::Closed
    } else if !phone_bound {
        Status::PhoneRequired
    } else if score < tickets {
        Status::InsufficientTickets { tickets }
    } else if !can_bet || button != 2 {
        Status::Blocked
    } else {
        Status::Available { tickets }
    };
    Ok(Round {
        day,
        cutoff,
        bet_day: bet_day.to_owned(),
        status,
    })
}

/// # Errors
///
/// `tickets` 不在 1～5、網站拒絕或狀態格式改變時停止。
pub(crate) fn preflight(client: &Client, session: &Session, tickets: u64) -> Result<Plan> {
    if !(1..=MAX_TICKETS).contains(&tickets) {
        return Err(Error::stop(format!(
            "每日抽獎投入張數必須是 1 到 {MAX_TICKETS}，目前為 {tickets}"
        )));
    }
    let now = client.now();
    if now < fixed(START) {
        return Ok(Plan::OutsideWindow(Status::NotStarted));
    }
    if now >= fixed(END) {
        return Ok(Plan::OutsideWindow(Status::Ended));
    }
    let data = client.get(SITE, session, STATUS_PATH)?;
    Ok(Plan::Round(plan(&data, client.now(), tickets)?))
}

pub(crate) fn execute(
    client: &Client,
    session: &Session,
    mode: Mode,
    tickets: u64,
    initial: Plan,
) -> Result<Status> {
    let initial = match initial {
        Plan::Round(round) => round,
        Plan::OutsideWindow(status) => return Ok(status),
    };
    if mode == Mode::Query {
        return Ok(initial.status);
    }
    if client.now().with_timezone(&taipei()).date_naive() != initial.day {
        return Err(Error::stop("每日抽獎已跨日，請重新查詢"));
    }
    if !matches!(
        initial.status,
        Status::Available { .. }
            | Status::InsufficientTickets { .. }
            | Status::PhoneRequired
            | Status::Blocked
    ) {
        return Ok(initial.status);
    }

    // 先領取的獎勵可能增加可用券數。
    let Plan::Round(fresh) = preflight(client, session, tickets)? else {
        return Err(Error::stop("每日抽獎已跨日或截止，請重新查詢"));
    };
    if fresh.day != initial.day {
        return Err(Error::stop("每日抽獎已跨日，請重新查詢"));
    }
    if fresh.status != (Status::Available { tickets }) {
        return Ok(fresh.status);
    }
    let now = client.now().with_timezone(&taipei());
    if now.date_naive() != fresh.day
        || now >= fresh.cutoff
        || now < fixed(START)
        || now >= fixed(END)
    {
        return Err(Error::stop("每日抽獎已跨日或超過截止時間，停止投入"));
    }
    post_once(
        client,
        SITE,
        session,
        SUBMIT_PATH,
        Some(&json!({"bet_day": fresh.bet_day, "ticket_count": tickets})),
    )?;
    let unconfirmed = || Error::stop("每日抽獎已送出但結果未確認；先查狀態，勿直接重送");
    match preflight(client, session, tickets).map_err(|_| unconfirmed())? {
        Plan::Round(after)
            if after.day == fresh.day
                && after.status
                    == (Status::AlreadyParticipated {
                        ticket_count: tickets,
                    }) =>
        {
            Ok(Status::Confirmed { tickets })
        }
        _ => Err(unconfirmed()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

    use super::*;
    use crate::testing::{MockTransport, TestClock};
    use crate::{HttpError, Method, Request};

    const NOON: &str = "2026-11-28T12:00:00+08:00";

    fn status(changes: Value) -> Value {
        let mut data = json!({
            "bet_id": 0, "ticket_count": 0, "score": 5, "button_status": 2,
            "can_bet": true, "phone_bound": true, "max_tickets": 5,
            "display_date": "2026-11-28", "bet_day": "20261128",
            "bet_deadline": "2026-11-28T16:00:00+08:00",
            "server_time": "2026-11-28T12:00:00.123456789+08:00",
        });
        data.as_object_mut()
            .expect("預設狀態應為物件")
            .extend(changes.as_object().expect("測試變更應為物件").clone());
        data
    }

    fn client(mock: MockTransport, clock: Arc<TestClock>) -> (Client, Arc<MockTransport>) {
        let mock = Arc::new(mock);
        (Client::new(mock.clone(), clock), mock)
    }

    fn methods(mock: &MockTransport) -> Vec<Method> {
        mock.calls().into_iter().map(|req| req.method).collect()
    }

    fn check_status_request(req: &Request) {
        assert_eq!(req.method, Method::Get);
        assert!(req.url.ends_with(STATUS_PATH), "{}", req.url);
    }

    fn run(client: &Client, mode: Mode) -> Result<Status> {
        run_tickets(client, mode, MAX_TICKETS)
    }

    fn run_tickets(client: &Client, mode: Mode, tickets: u64) -> Result<Status> {
        let session = Session::for_test(SITE);
        let initial = preflight(client, &session, tickets)?;
        execute(client, &session, mode, tickets, initial)
    }

    #[test]
    fn query_only_reads_status_once() {
        let (client, mock) = client(
            MockTransport::new(|req| {
                check_status_request(req);
                MockTransport::ok_json(status(json!({})))
            }),
            Arc::new(TestClock::at(NOON)),
        );
        assert_eq!(
            run(&client, Mode::Query).expect("應可唯讀查詢"),
            Status::Available { tickets: 5 }
        );
        assert_eq!(methods(&mock), [Method::Get]);
    }

    #[test]
    fn custom_ticket_count_checks_score_posts_and_confirms_that_count() {
        let submitted = AtomicBool::new(false);
        let (three, mock) = client(
            MockTransport::new(move |req| {
                if req.method == Method::Post {
                    let payload: Value =
                        serde_json::from_str(req.body.as_deref().expect("投入應有 payload"))
                            .expect("payload 應可解析");
                    assert_eq!(payload["ticket_count"], json!(3));
                    submitted.store(true, SeqCst);
                    return MockTransport::ok_json(json!({}));
                }
                check_status_request(req);
                MockTransport::ok_json(if submitted.load(SeqCst) {
                    status(
                        json!({"bet_id": 7, "ticket_count": 3, "can_bet": false, "button_status": 3}),
                    )
                } else {
                    status(json!({"score": 3}))
                })
            }),
            Arc::new(TestClock::at(NOON)),
        );
        assert_eq!(
            run_tickets(&three, Mode::Claim, 3).expect("3 張券應可投入 3 張"),
            Status::Confirmed { tickets: 3 }
        );
        assert_eq!(
            methods(&mock),
            [Method::Get, Method::Get, Method::Post, Method::Get]
        );

        for tickets in [0, 6] {
            let (invalid, mock) = client(
                MockTransport::new(|req| panic!("張數無效不應送出請求：{}", req.url)),
                Arc::new(TestClock::at(NOON)),
            );
            assert!(run_tickets(&invalid, Mode::Claim, tickets).is_err());
            assert!(mock.calls().is_empty());
        }
    }

    #[test]
    fn outside_activity_window_sends_no_requests() {
        for (now, expected) in [
            ("2026-11-11T07:59:59+08:00", Status::NotStarted),
            ("2027-01-02T00:00:00+08:00", Status::Ended),
        ] {
            let (client, mock) = client(
                MockTransport::new(|req| panic!("活動窗外不應送出請求：{}", req.url)),
                Arc::new(TestClock::at(now)),
            );
            assert_eq!(run(&client, Mode::Claim).expect("活動窗外應略過"), expected);
            assert!(mock.calls().is_empty());
        }
    }

    #[test]
    fn missing_bet_day_sends_empty_and_explicit_formats_are_preserved() {
        for (bet_day, button) in [(None, 3), (Some("20261128"), 4), (Some("2026-11-28"), 5)] {
            let submitted = AtomicBool::new(false);
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    if req.method == Method::Post {
                        assert!(req.url.ends_with(SUBMIT_PATH), "{}", req.url);
                        let payload: Value =
                            serde_json::from_str(req.body.as_deref().expect("投入應有 payload"))
                                .expect("payload 應可解析");
                        assert_eq!(
                            payload,
                            json!({"bet_day": bet_day.unwrap_or_default(), "ticket_count": 5})
                        );
                        assert!(!submitted.swap(true, SeqCst), "投入請求只能送一次");
                        return MockTransport::ok_json(json!({}));
                    }
                    check_status_request(req);
                    let mut data = if submitted.load(SeqCst) {
                        status(
                            json!({"bet_id": 42, "ticket_count": 5, "can_bet": false, "button_status": button}),
                        )
                    } else {
                        status(json!({}))
                    };
                    if let Some(bet_day) = bet_day {
                        data["bet_day"] = json!(bet_day);
                    } else {
                        data.as_object_mut()
                            .expect("狀態應為物件")
                            .remove("bet_day");
                    }
                    MockTransport::ok_json(data)
                }),
                Arc::new(TestClock::at(NOON)),
            );
            assert_eq!(
                run(&client, Mode::Claim).expect("應確認投入 5 張"),
                Status::Confirmed { tickets: 5 }
            );
            assert_eq!(
                methods(&mock),
                [Method::Get, Method::Get, Method::Post, Method::Get]
            );
        }
    }

    #[test]
    fn partial_bets_blocked_ineligible_and_past_cutoff_never_post() {
        let mut cases = vec![
            (
                NOON,
                json!({"score": 4}),
                Status::InsufficientTickets { tickets: 5 },
            ),
            (NOON, json!({"phone_bound": false}), Status::PhoneRequired),
            (NOON, json!({"can_bet": false}), Status::Blocked),
            (NOON, json!({"button_status": 4}), Status::Closed),
            (
                "2026-11-28T16:00:00+08:00",
                json!({"bet_deadline": "2026-11-28T16:01:00+08:00"}),
                Status::Closed,
            ),
            (
                NOON,
                json!({"server_time": "2026-11-28T16:00:00.123456789+08:00"}),
                Status::Closed,
            ),
            (
                NOON,
                json!({"bet_deadline": "2026-11-28T12:00:00+08:00"}),
                Status::Closed,
            ),
        ];
        for ticket_count in 1..=4 {
            cases.push((NOON, json!({"bet_id": 42, "ticket_count": ticket_count, "can_bet": false, "button_status": 3}),
                Status::AlreadyParticipated { ticket_count }));
        }
        for (now, changes, expected) in cases {
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    check_status_request(req);
                    MockTransport::ok_json(status(changes.clone()))
                }),
                Arc::new(TestClock::at(now)),
            );
            assert_eq!(run(&client, Mode::Claim).expect("應回報略過狀態"), expected);
            assert!(!methods(&mock).contains(&Method::Post));
        }
    }

    #[test]
    fn inconsistent_round_dates_and_typed_fields_stop_before_post() {
        for changes in [
            json!({"display_date": "2026-11-29"}),
            json!({"server_time": "2026-11-28T16:00:00-01:00"}),
            json!({"bet_deadline": "2026-11-29T16:00:00+08:00"}),
            json!({"bet_day": "20261129"}),
            json!({"bet_day": 20261128}),
            json!({"score": true}),
            json!({"phone_bound": 1}),
            json!({"max_tickets": 4}),
            json!({"ticket_count": 1}),
        ] {
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    check_status_request(req);
                    MockTransport::ok_json(status(changes.clone()))
                }),
                Arc::new(TestClock::at(NOON)),
            );
            assert!(run(&client, Mode::Claim).is_err());
            assert_eq!(methods(&mock), [Method::Get]);
        }
    }

    #[test]
    fn midnight_between_initial_and_execution_stops_without_further_requests() {
        let clock = Arc::new(TestClock::at(NOON));
        let (client, mock) = client(
            MockTransport::new(|req| {
                check_status_request(req);
                MockTransport::ok_json(status(json!({})))
            }),
            clock.clone(),
        );
        let session = Session::for_test(SITE);
        let initial = preflight(&client, &session, MAX_TICKETS).expect("初次預查應成功");
        clock.set("2026-11-29T00:00:00+08:00");
        let error =
            execute(&client, &session, Mode::Claim, MAX_TICKETS, initial).expect_err("跨日應停止");
        assert!(error.to_string().contains("跨日"), "{error}");
        assert_eq!(methods(&mock), [Method::Get]);
    }

    #[test]
    fn status_get_that_crosses_cutoff_does_not_submit() {
        let clock = Arc::new(TestClock::at(NOON));
        let mock_clock = clock.clone();
        let requested = AtomicBool::new(false);
        let (client, mock) = client(
            MockTransport::new(move |req| {
                check_status_request(req);
                if requested.swap(true, SeqCst) {
                    mock_clock.set("2026-11-28T16:00:00+08:00");
                }
                MockTransport::ok_json(status(json!({})))
            }),
            clock,
        );
        assert_eq!(
            run(&client, Mode::Claim).expect("重查期間已達截止"),
            Status::Closed
        );
        assert_eq!(methods(&mock), [Method::Get, Method::Get]);
    }

    #[test]
    fn timeout_or_unverified_post_stops_once_and_warns_against_resending() {
        for after in [
            None,
            Some(json!({})),
            Some(json!({"bet_id": 42, "ticket_count": 4, "can_bet": false, "button_status": 3})),
            Some(json!({"bet_id": 42, "ticket_count": 5, "can_bet": true, "button_status": 3})),
            Some(json!({"bet_id": 42, "ticket_count": 5, "can_bet": false, "button_status": 2})),
        ] {
            let timeout = after.is_none();
            let submitted = AtomicBool::new(false);
            let (client, mock) = client(
                MockTransport::new(move |req| {
                    if req.method == Method::Post {
                        assert!(req.url.ends_with(SUBMIT_PATH), "{}", req.url);
                        assert!(!submitted.swap(true, SeqCst), "失敗後不可重送");
                        return if timeout {
                            Err(HttpError {
                                timeout: true,
                                message: "模擬逾時".to_owned(),
                            })
                        } else {
                            MockTransport::ok_json(json!({}))
                        };
                    }
                    check_status_request(req);
                    let changes = if submitted.load(SeqCst) {
                        after.as_ref().expect("確認資料應存在").clone()
                    } else {
                        json!({})
                    };
                    MockTransport::ok_json(status(changes))
                }),
                Arc::new(TestClock::at(NOON)),
            );
            let error = run(&client, Mode::Claim).expect_err("未確認投入應停止");
            assert!(
                error.to_string().contains("未確認") && error.to_string().contains("勿直接重送"),
                "{error}"
            );
            let mut expected = vec![Method::Get, Method::Get, Method::Post];
            if !timeout {
                expected.push(Method::Get);
            }
            assert_eq!(methods(&mock), expected);
        }
    }
}
