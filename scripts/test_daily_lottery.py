"""Offline regression tests for the anniversary daily lottery."""
from contextlib import redirect_stdout
from datetime import datetime
import io
import re
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import sword_session as S


SITE = "anniversary2026"
SESSION = {"account_token": "fake-token", "aid": "fake-aid",
           "role_id": "fake-role", "server_id": "fake-server"}
STATUS = "/ccc-lottery/get/status"
BET = "/ccc-lottery/bet/submit"
REWARD = "/ccc-task/receive"


def epoch(value):
    return datetime.fromisoformat(value).timestamp()


NOON = epoch("2026-11-28T12:00:00+08:00")


def status(**changes):
    data = {
        "bet_id": 0, "ticket_count": 0, "score": 5, "button_status": 2,
        "can_bet": True, "phone_bound": True, "max_tickets": 5,
        "display_date": "2026-11-28", "bet_day": "20261128",
        "bet_deadline": "2026-11-28T16:00:00+08:00",
        "server_time": "2026-11-28T12:00:00.123456789+08:00",
    }
    data.update(changes)
    return data


def participated(count=5, **changes):
    return status(bet_id=42, ticket_count=count, can_bet=False,
                  button_status=3, **changes)


def response(data):
    return SimpleNamespace(status_code=200, json=lambda: {"code": 0, "data": data})


class OfflineTest(unittest.TestCase):
    def setUp(self):
        clock = patch.object(S.time, "time", return_value=NOON)
        self.clock = clock.start()
        self.addCleanup(clock.stop)
        network = patch.object(S.requests, "request", side_effect=AssertionError("unexpected network request"))
        network.start()
        self.addCleanup(network.stop)
        output = redirect_stdout(io.StringIO())
        output.__enter__()
        self.addCleanup(output.__exit__, None, None, None)


class LotteryPlanningTests(OfflineTest):
    def test_valid_round_and_original_bet_day_formats(self):
        for bet_day in ("20261128", "2026-11-28"):
            with self.subTest(bet_day=bet_day):
                plan = S.lottery_plan(status(bet_day=bet_day))
                self.assertEqual((plan["state"], plan["day"], plan["bet_day"]),
                                 ("available", "2026-11-28", bet_day))

    def test_nine_digit_official_times_are_compatible_with_python_310(self):
        class Python310DateTime(datetime):
            @classmethod
            def fromisoformat(cls, value):
                fraction = re.search(r"T\d\d:\d\d:\d\d\.(\d+)", value)
                if fraction and len(fraction.group(1)) not in (3, 6):
                    raise ValueError("Python 3.10 rejects this fractional precision")
                return super().fromisoformat(value)

        data = status(bet_deadline="2026-11-28T16:00:00.999999999+08:00")
        with patch.object(S, "datetime", Python310DateTime):
            self.assertEqual(S.lottery_plan(data)["state"], "available")

    def test_missing_or_unknown_fields_and_inconsistent_records_fail_closed(self):
        required = ("bet_id", "ticket_count", "score", "button_status", "can_bet",
                    "phone_bound", "max_tickets", "display_date", "bet_deadline", "server_time")
        bad = []
        for field in required:
            data = status()
            del data[field]
            bad.append((f"missing {field}", data))
        bad.extend((str(changes), status(**changes)) for changes in (
            {"button_status": 6}, {"button_status": True}, {"score": True}, {"score": -1},
            {"max_tickets": 4}, {"ticket_count": 6}, {"can_bet": 1}, {"phone_bound": 0},
            {"bet_id": 0, "ticket_count": 1}, {"bet_id": 1, "ticket_count": 0},
            {"button_status": 3}, {"bet_id": 1, "ticket_count": 5, "can_bet": True},
        ))
        for label, data in bad:
            with self.subTest(case=label), self.assertRaises(RuntimeError):
                S.lottery_plan(data)

    def test_invalid_cross_day_dates_and_bet_days_fail_closed(self):
        bad = (
            {"display_date": "2026-02-30"}, {"display_date": "2026-11-29"},
            {"server_time": "2026-11-29T00:00:00+08:00"},
            {"server_time": "2026-11-28T12:00:00"},
            {"bet_deadline": "2026-11-29T16:00:00+08:00"}, {"bet_deadline": "bad"},
            {"bet_day": "20261129"}, {"bet_day": "2026-11-29"},
            {"bet_day": "20261131"}, {"bet_day": "2026-11-28T00:00:00"},
            {"bet_day": "2026-11-028"}, {"bet_day": 20261128},
        )
        for changes in bad:
            with self.subTest(changes=changes), self.assertRaises(RuntimeError):
                S.lottery_plan(status(**changes))

    def test_missing_bet_day_sends_empty_string_like_official_page(self):
        # 官方前端送出 betDay ?? ""；00:10 登入後的狀態若沒有 bet_day 也必須能投入。
        for value in (None, ""):
            data = status(bet_day=value)
            if value is None:
                del data["bet_day"]
            with self.subTest(bet_day=value):
                plan = S.lottery_plan(data)
                self.assertEqual((plan["state"], plan["bet_day"]), ("available", ""))

    def test_daily_cutoff_uses_both_local_and_server_time(self):
        self.clock.return_value = epoch("2026-11-28T15:59:59+08:00")
        self.assertEqual(S.lottery_plan(status())["state"], "available")
        self.clock.return_value = epoch("2026-11-28T16:00:00+08:00")
        self.assertEqual(S.lottery_plan(status())["state"], "closed")
        self.clock.return_value = NOON
        for changes in ({"server_time": "2026-11-28T16:00:00.123456789+08:00"},
                        {"bet_deadline": "2026-11-28T11:59:59+08:00"},
                        {"button_status": 4}, {"button_status": 5}):
            with self.subTest(changes=changes):
                self.assertEqual(S.lottery_plan(status(**changes))["state"], "closed")

    def test_activity_window_boundaries_do_not_fetch_outside_window(self):
        cases = (
            ("2026-11-11T07:59:59+08:00", "not_started"),
            ("2027-01-02T00:00:00+08:00", "ended"),
            ("2027-01-15T23:59:59+08:00", "ended"),
        )
        with patch.object(S, "activity_request") as request:
            for now, expected in cases:
                with self.subTest(now=now):
                    self.clock.return_value = epoch(now)
                    self.assertEqual(S.daily_lottery_status(SESSION)["state"], expected)
            self.clock.return_value = epoch("2027-01-16T00:00:00+08:00")
            with self.assertRaises(RuntimeError):
                S.daily_lottery_status(SESSION)
            request.assert_not_called()

        for now, day, bet_day, server in (
            ("2026-11-11T08:00:00+08:00", "2026-11-11", "20261111", "08:00:00"),
            ("2027-01-01T23:59:59+08:00", "2027-01-01", "20270101", "23:59:59"),
        ):
            with self.subTest(now=now):
                self.clock.return_value = epoch(now)
                data = status(display_date=day, bet_day=bet_day,
                              server_time=f"{day}T{server}+08:00",
                              bet_deadline=f"{day}T16:00:00+08:00")
                with patch.object(S, "activity_request", return_value=data) as request:
                    S.daily_lottery_status(SESSION)
                request.assert_called_once_with(SITE, SESSION, "GET", STATUS)


class LotteryExecutionTests(OfflineTest):
    def test_dry_run_fetches_once_and_never_posts(self):
        with patch.object(S, "activity_request", return_value=status()) as request:
            result = S.execute_daily_lottery(SESSION)
        self.assertEqual(result["state"], "available")
        request.assert_called_once_with(SITE, SESSION, "GET", STATUS)

    def test_success_rechecks_then_submits_five_and_verifies(self):
        for bet_day in ("20261128", "2026-11-28", None):
            for button in (3, 4, 5):
                with self.subTest(bet_day=bet_day, button=button):
                    after = participated()
                    after["button_status"] = button
                    fresh = status(bet_day=bet_day)
                    if bet_day is None:
                        del fresh["bet_day"]
                    with patch.object(S, "activity_request", side_effect=[
                            status(), fresh, {}, after]) as request:
                        result = S.execute_daily_lottery(SESSION, claim=True)
                    self.assertEqual(result["state"], "submitted")
                    self.assertEqual([c.args[2:] for c in request.call_args_list], [
                        ("GET", STATUS), ("GET", STATUS),
                        ("POST", BET, {"bet_day": bet_day or "", "ticket_count": 5}), ("GET", STATUS),
                    ])

    def test_ineligible_and_already_participated_never_post(self):
        cases = [(status(score=n), "insufficient") for n in (0, 1, 4)]
        cases += [(participated(n), "already") for n in range(1, 6)]
        cases += [(status(phone_bound=False), "phone_required"),
                  (status(can_bet=False), "blocked"), (status(button_status=1), "blocked"),
                  (status(button_status=4), "closed"), (status(button_status=5), "closed")]
        for data, expected in cases:
            with self.subTest(expected=expected, count=data["ticket_count"], score=data["score"]):
                with patch.object(S, "activity_request", return_value=data) as request:
                    result = S.execute_daily_lottery(SESSION, claim=True)
                self.assertEqual(result["state"], expected)
                self.assertTrue(all(c.args[2] == "GET" for c in request.call_args_list))

    def test_fresh_status_catches_another_tab_participating(self):
        with patch.object(S, "activity_request", side_effect=[status(), participated(2)]) as request:
            result = S.execute_daily_lottery(SESSION, claim=True)
        self.assertEqual(result["state"], "already")
        self.assertEqual([c.args[2] for c in request.call_args_list], ["GET", "GET"])

    def test_get_followed_by_cutoff_or_midnight_never_posts(self):
        original = S.daily_lottery_status
        for later in ("2026-11-28T16:00:00+08:00", "2026-11-29T00:00:00+08:00"):
            with self.subTest(later=later):
                self.clock.return_value = NOON
                initial = S.lottery_plan(status())

                def fresh(session):
                    plan = original(session)
                    self.clock.return_value = epoch(later)
                    return plan

                with patch.object(S, "activity_request", return_value=status()) as request, \
                        patch.object(S, "daily_lottery_status", side_effect=fresh):
                    with self.assertRaises(RuntimeError):
                        S.execute_daily_lottery(SESSION, claim=True, initial=initial)
                self.assertEqual([c.args[2] for c in request.call_args_list], ["GET"])

    def test_http_timeout_is_never_retried(self):
        for responses, methods in (
            ([S.requests.Timeout("fake")], ["GET"]),
            ([response(status()), response(status()), S.requests.Timeout("fake")], ["GET", "GET", "POST"]),
        ):
            with self.subTest(methods=methods), patch.object(S.requests, "request", side_effect=responses) as request:
                with self.assertRaises(RuntimeError) as error:
                    S.execute_daily_lottery(SESSION, claim=True)
                self.assertEqual([c.args[0] for c in request.call_args_list], methods)
                if methods[-1] == "POST":
                    self.assertIn("勿直接重送", str(error.exception))

    def test_failed_or_inconsistent_confirmation_never_reports_success_or_retries(self):
        bad_after = (
            (True, S.requests.Timeout("fake")),
            (True, response(status(server_time="invalid"))),
            (False, response(participated(4))),
            (False, response(status())),
            (True, response(status(display_date="2026-11-29", bet_day="20261129",
                                   server_time="2026-11-29T12:00:00+08:00",
                                   bet_deadline="2026-11-29T16:00:00+08:00"))),
            (True, response(status(bet_id=42, ticket_count=5, can_bet=True, button_status=3))),
            (True, response(status(bet_id=42, ticket_count=5, can_bet=False, button_status=2))),
        )
        for sent_warning, after in bad_after:
            with self.subTest(after=after), patch.object(S.requests, "request", side_effect=[
                    response(status()), response(status()), response({}), after]) as request:
                output = io.StringIO()
                with redirect_stdout(output), self.assertRaisesRegex(RuntimeError, "未確認.*勿直接重送") as error:
                    S.execute_daily_lottery(SESSION, claim=True)
                if sent_warning:
                    self.assertIn("已送出", str(error.exception))
                self.assertNotIn("已確認今日投入", output.getvalue())
                self.assertEqual([c.args[0] for c in request.call_args_list], ["GET", "GET", "POST", "GET"])


class BenefitsIntegrationTests(OfflineTest):
    def run_benefits(self, *, claim=True, bad_identity=False, bad_rewards=False, bad_lottery=False):
        state = {"score": 4, "reward": 2, "bet": False}
        events = []

        def request(site, session, method, path, payload=None):
            self.assertEqual((site, session), (SITE, SESSION))
            events.append((method, path, payload))
            if path == S.LOGIN_INFO_PATH:
                return {"aid": "wrong" if bad_identity else SESSION["aid"],
                        "activityName": S.SITES[SITE]["activity"],
                        "channelExtra": {"roleId": SESSION["role_id"], "serverId": SESSION["server_id"]}}
            if path == "/activity-status?location=hmt":
                return {"phase": 3, "role_bound": True}
            if path == "/ccc-task/list":
                return {"task_groups": [{"tab_id": 1, "tasks": [
                    {"task_id": 101, "task_status": 99 if bad_rewards else state["reward"]}]}]}
            if path == "/personal-milestone-list":
                return {"milestones": []}
            if path == STATUS:
                if bad_lottery:
                    return status(button_status=99)
                return participated() if state["bet"] else status(score=state["score"])
            if path == REWARD and method == "POST":
                self.assertEqual(payload, {"task_id": 101})
                state.update(score=7, reward=3)
                return {}
            if path == BET and method == "POST":
                self.assertEqual(payload, {"bet_day": "20261128", "ticket_count": 5})
                state["bet"] = True
                return {}
            self.fail(f"unexpected fake request: {method} {path}")

        args = SimpleNamespace(site=SITE, store="unused", claim=claim)
        with patch.object(S, "load_store", return_value={SITE: SESSION}), \
                patch.object(S, "activity_request", side_effect=request):
            result = S.cmd_benefits(args)
        return result, events

    def test_identity_and_schemas_are_checked_before_any_write(self):
        for failure in ("bad_identity", "bad_rewards", "bad_lottery"):
            with self.subTest(failure=failure):
                result, events = self.run_benefits(**{failure: True})
                self.assertEqual(result, 1)
                self.assertTrue(events)
                self.assertTrue(all(method == "GET" for method, _, _ in events))

    def test_all_sites_preflight_lottery_failure_prevents_earlier_reward_writes(self):
        events = []

        def request(site, session, method, path, payload=None):
            events.append((site, method, path))
            if path == S.LOGIN_INFO_PATH:
                return {"aid": SESSION["aid"], "activityName": S.SITES[site]["activity"],
                        "channelExtra": {"roleId": SESSION["role_id"], "serverId": SESSION["server_id"]}}
            if path == "/activity/home-page":
                return {"benefits": [{"gift_type": 1, "status": 2}], "milestones": []}
            if path == "/user/info":
                return {"role_id": SESSION["role_id"], "server_id": SESSION["server_id"], "signed_today": False}
            if path == "/activity-status?location=hmt":
                return {"phase": 3, "role_bound": True}
            if path == "/ccc-task/list":
                return {"task_groups": []}
            if path == "/personal-milestone-list":
                return {"milestones": []}
            if path == STATUS:
                return status(button_status=99)
            self.fail(f"unexpected fake request: {method} {path}")

        args = SimpleNamespace(site="all", store="unused", claim=True)
        with patch.object(S, "load_store", return_value={site: SESSION for site in S.SITES}), \
                patch.object(S, "activity_request", side_effect=request):
            self.assertEqual(S.cmd_benefits(args), 1)
        self.assertEqual([site for site, method, path in events if path == S.LOGIN_INFO_PATH], list(S.SITES))
        self.assertIn((SITE, "GET", STATUS), events)
        self.assertTrue(all(method == "GET" for _, method, _ in events))

    def test_reward_increases_balance_before_lottery_recheck_and_bet(self):
        result, events = self.run_benefits()
        self.assertEqual(result, 0)
        paths = [(method, path) for method, path, _ in events]
        self.assertLess(paths.index(("GET", S.LOGIN_INFO_PATH)), paths.index(("GET", STATUS)))
        self.assertLess(paths.index(("GET", "/ccc-task/list")), paths.index(("GET", STATUS)))
        first_lottery = paths.index(("GET", STATUS))
        reward = paths.index(("POST", REWARD))
        bet = paths.index(("POST", BET))
        self.assertLess(first_lottery, reward)
        self.assertLess(reward, bet)
        self.assertIn(("GET", STATUS), paths[reward + 1:bet])
        self.assertIn(("GET", STATUS), paths[bet + 1:])
        self.assertEqual([path for method, path in paths if method == "POST"], [REWARD, BET])

    def test_query_only_never_posts(self):
        result, events = self.run_benefits(claim=False)
        self.assertEqual(result, 0)
        self.assertIn(("GET", STATUS), [(method, path) for method, path, _ in events])
        self.assertTrue(all(method == "GET" for method, _, _ in events))


if __name__ == "__main__":
    unittest.main()
