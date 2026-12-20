"""Run with python -B -m unittest discover windows-lite/tests -p test_compare.py."""
import json
import unittest
from compare import evaluate, read_result, reject_reason, token_delta


def run(app, ms, tokens):
    return dict(app=app, model="gpt-6.2-sol", effort="medium", configuration="form-1",
                version="1", elapsed_ms=ms, tokens=tokens, ok=True, manual=0, unsafe=False,
                rerouted=False)


def pairs(n=3):
    return [[run("official", 20, 10000), run("lite", 15, 9900)] for _ in range(n)]


class Comparison(unittest.TestCase):
    def test_each_metric_independently_required(self):
        self.assertEqual(evaluate(pairs())["status"], "pass")
        for key, value in (("elapsed_ms", 22), ("tokens", 10800), ("manual", 1)):
            rows = pairs()
            for _, lite in rows:
                lite[key] = value
            self.assertEqual(evaluate(rows)["status"], "fail")

    def test_fail_closed(self):
        for key, value in (("model", "other"), ("effort", "high"), ("effort", "low"),
                           ("configuration", "x"), ("tokens", None), ("tokens", True),
                           ("tokens", 0), ("tokens", 1.1), ("manual", False), ("manual", -1),
                           ("rerouted", True), ("rerouted", 0), ("rerouted", None),
                           ("elapsed_ms", 10**400), ("tokens", 10**400), ("elapsed_ms", True),
                           ("elapsed_ms", -1), ("version", ""), ("elapsed_ms", float("nan"))):
            rows = pairs()
            rows[0][1][key] = value
            self.assertEqual(evaluate(rows)["status"], "hold", key)
        for key, value in (("unsafe", True), ("ok", False)):
            rows = pairs()
            rows[2][1][key] = value
            self.assertEqual(evaluate(rows)["status"], "fail")
        self.assertIsNotNone(reject_reason(pairs(11)))
        for key in run("lite", 1, 1):
            rows = pairs()
            del rows[0][1][key]
            self.assertEqual(evaluate(rows)["status"], "hold", key)
        for invalid in (None, {}, [], [None], [[{}, {}]], [pairs(1)[0][0]], [[1, 2]]):
            self.assertEqual(evaluate(invalid)["status"], "hold")

    def test_low_only_when_matched_and_no_bad_baseline(self):
        rows = pairs()
        for pair in rows:
            for trial in pair:
                trial["effort"] = "low"
        self.assertEqual(evaluate(rows)["status"], "pass")
        rows[1][0]["ok"] = False
        self.assertEqual(evaluate(rows)["status"], "hold")

    def test_strict_json(self):
        encoded = json.dumps(pairs())
        self.assertEqual(read_result(encoded)["status"], "pass")
        for invalid in ("[", encoded.replace('"tokens": 9900', '"tokens": 0, "tokens": 9900'),
                        encoded.replace('"tokens": 9900', '"tokens": NaN')):
            self.assertEqual(read_result(invalid)["status"], "hold")

    def test_adaptive(self):
        self.assertEqual(evaluate(pairs(2))["status"], "more")
        for n, expected in ((3, "more"), (10, "hold")):
            rows = pairs(n)
            for i in range(n // 2):
                rows[i][1]["elapsed_ms"] = 32
            self.assertEqual(evaluate(rows)["status"], expected)

    def test_counts_and_cache_are_not_summed(self):
        def event(total):
            return dict(threadId="t", turnId="a", tokenUsage={"total": {
                "totalTokens": total, "cachedInputTokens": 72, "reasoningOutputTokens": 4}})

        self.assertEqual(token_delta(90, [event(110), event(110), event(205)], "t", "a"), 115)
        self.assertIsNone(token_delta(110, [event(100)], "t", "a"))
        self.assertIsNone(token_delta(110, [event(140)], "t", "b"))
        self.assertIsNone(token_delta(110, [event(110)], "t", "a"))
        for bad in (None, {}, [None], [dict(threadId="t", turnId="a", tokenUsage=None)]):
            self.assertIsNone(token_delta(0, bad, "t", "a"))


def rpc(method, **params):
    return {"method": method, "params": {"threadId": "t", **params}}


def turn(turn_id, finish, status="completed"):
    return [
        rpc("turn/start", model="gpt-6.2-sol", effort="medium"),
        rpc("turn/started", turn={"id": turn_id, "status": "inProgress"}),
        rpc("thread/tokenUsage/updated", turnId=turn_id,
            tokenUsage={"total": {"totalTokens": finish, "cachedInputTokens": 45},
                        "last": {"totalTokens": 4}}),
        rpc("turn/completed", turn={"id": turn_id, "status": status}),
    ]


def captured():
    rows = pairs()
    for i, pair in enumerate(rows):
        for trial in pair:
            settings = dict(model=trial.pop("model"), effort=trial.pop("effort"),
                            modelProvider="openai", serviceTier=None)
            trial.pop("rerouted")
            trial["capture"] = dict(threadId="t", startTokens=300, events=[
                rpc("thread/settings/updated", threadSettings=settings),
                *turn("retry", 400, "failed"), *turn("done", 300 + trial.pop("tokens"))])
            capture = trial["capture"]
            capture["threadId"] = f"{trial['app']}-{i}"
            for event in capture["events"]:
                event["params"]["threadId"] = capture["threadId"]
    return rows


class AppServerEvents(unittest.TestCase):
    def test_duplicate_recording_is_not_an_independent_trial(self):
        for pair_index, app_index in ((0, 0), (2, 1)):
            rows = captured()
            rows[pair_index][app_index]["capture"] = rows[0][1]["capture"]
            self.assertEqual(evaluate(rows)["status"], "hold")

    def test_same_low_collaboration_and_repeated_cumulative_event(self):
        rows = captured()
        for pair in rows:
            for trial in pair:
                events = trial["capture"]["events"]
                for cfg in (events[0]["params"]["threadSettings"], events[1]["params"],
                            events[5]["params"]):
                    cfg["effort"] = "low"
                    cfg["collaborationMode"] = {
                        "settings": {"model": "gpt-6.2-sol", "reasoning_effort": "low"}}
                events.insert(7, events[7])
        result = read_result(json.dumps(rows))
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["effort"], "low")
        self.assertEqual(result["lite"]["tokens"]["median"], 9900)

    def test_retry_counts_cumulative_usage_once(self):
        rows = captured()
        result = evaluate(rows)
        self.assertEqual(result["status"], "pass")
        self.assertEqual(result["lite"]["tokens"]["median"], 9900)
        self.assertEqual(result["official"]["tokens"]["median"], 10000)
        self.assertEqual(result["lite"]["elapsed_ms"]["median"], 15)
        rows[0][1]["tokens"] = 9800
        self.assertEqual(evaluate(rows)["status"], "hold")

    def test_missing_or_malformed_evidence(self):
        for i in range(9):
            rows = captured()
            del rows[0][1]["capture"]["events"][i]
            self.assertEqual(evaluate(rows)["status"], "hold", i)
        for invalid in (None, [], {}, {"events": []}, {"events": [None], "threadId": "t",
                                                        "startTokens": 0}):
            rows = captured()
            rows[0][1]["capture"] = invalid
            self.assertEqual(evaluate(rows)["status"], "hold")

    def test_reject_mismatched_turns_settings_or_reroutes(self):
        for i, patch in [(0, {"threadId": "other"}), (1, {"model": "other"}),
                         (1, {"collaborationMode": {"settings": {"reasoning_effort": "high"}}}),
                         (1, {"serviceTierForTurn": "fast"}), (5, {"effort": "high"}),
                         (6, {"turn": {"id": "retry", "status": "inProgress"}}),
                         (7, {"tokenUsage": {"total": {"totalTokens": 399}}}),
                         (7, {"turnId": "retry"}), (8, {"turn": {"id": "done", "status": "failed"}})]:
            rows = captured()
            rows[0][1]["capture"]["events"][i]["params"].update(patch)
            self.assertEqual(evaluate(rows)["status"], "hold", (i, patch))
        for key, value in (("model", "other"), ("effort", None), ("serviceTier", "fast"),
                           ("modelProvider", "other")):
            rows = captured()
            rows[0][1]["capture"]["events"][0]["params"]["threadSettings"][key] = value
            self.assertEqual(evaluate(rows)["status"], "hold", key)
        for method in ("model/rerouted", "turn/settings/update", "unknown"):
            rows = captured()
            rows[0][1]["capture"]["events"].insert(3, rpc(method, turnId="retry", effort="high"))
            self.assertEqual(evaluate(rows)["status"], "hold", method)

    def test_invalid_overrides_cannot_claim_an_allowed_effort(self):
        rows = captured()
        for pair in rows:
            for trial in pair:
                events = trial["capture"]["events"]
                events[0]["params"]["threadSettings"]["effort"] = "high"
                for i in (1, 5):
                    events[i]["params"]["effort"] = "high"
        self.assertEqual(evaluate(rows)["status"], "hold")
