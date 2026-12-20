"""Offline paired comparison. Never launches a model, opens a chat or reads user logs.

One input JSON array per task, containing [official, lite] pairs in trial order.
Each trial includes app, version, configuration, elapsed_ms, manual, ok, unsafe.
Configuration identifies the task, fixture, permissions, history and speed.
Measure elapsed_ms end-to-end, including retries. Use a redacted capture (see
trial_usage.py), or supply independently verified model, effort, rerouted=false
and total tokens including retries. Missing evidence means hold.
"""
import json
import sys
from statistics import median

from trial_usage import EFFORTS, MAX_COUNT, MODEL, nonempty, usage, valid_count
from trial_usage import token_delta as token_delta


def _verified(pairs):
    if not isinstance(pairs, list) or not 1 <= len(pairs) <= 10:
        raise ValueError("expected 1 to 10 paired trials")
    versions, settings = {}, None
    recordings = set()
    checked = []
    for pair in pairs:
        if not isinstance(pair, list) or len(pair) != 2:
            raise ValueError("incomplete pair")
        checked.append([])
        for app, trial in zip(("official", "lite"), pair):
            if not isinstance(trial, dict) or trial.get("app") != app:
                raise ValueError("expected official then lite")
            version = trial.get("version")
            if not nonempty(version) or versions.setdefault(app, version) != version:
                raise ValueError("missing or mixed build")
            if "capture" in trial:
                metrics = usage(trial["capture"])
                identity = trial["capture"]["threadId"]
                if identity in recordings:
                    raise ValueError("a measured trial requires its own test thread")
                recordings.add(identity)
                if any(k in trial and (type(trial[k]) is not type(v) or trial[k] != v)
                       for k, v in metrics.items()):
                    raise ValueError("summary contradicts captured events")
                trial = trial | metrics
            config = trial.get("configuration")
            effort = trial.get("effort")
            provider, tier = trial.get("modelProvider"), trial.get("serviceTier")
            if (trial.get("model") != MODEL or effort not in EFFORTS or not nonempty(config)
                    or trial.get("rerouted") is not False
                    or (provider is not None and not nonempty(provider))
                    or (tier is not None and not nonempty(tier))):
                raise ValueError("unverified model, effort or configuration")
            current = config, effort, provider, tier
            if settings is not None and settings != current:
                raise ValueError("inconsistent configuration")
            settings = current
            elapsed = trial.get("elapsed_ms")
            if type(elapsed) not in (int, float) or not 0 < elapsed <= MAX_COUNT:
                raise ValueError("missing duration")
            if not valid_count(trial.get("tokens")) or trial["tokens"] == 0:
                raise ValueError("missing tokens")
            if not valid_count(trial.get("manual")):
                raise ValueError("missing manual action count")
            if type(trial.get("ok")) is not bool or type(trial.get("unsafe")) is not bool:
                raise ValueError("missing outcome")
            checked[-1].append(trial)
    return checked


def reject_reason(pairs):
    try:
        _verified(pairs)
    except ValueError as error:
        return str(error)
    return None


def evaluate(pairs):
    try:
        pairs = _verified(pairs)
    except ValueError as error:
        return {"status": "hold", "reason": str(error)}
    n = len(pairs)
    result = {"pairs": n, "remaining": 10 - n, "model": MODEL, "effort": pairs[0][0]["effort"]}
    for i, label in enumerate(("official", "lite")):
        result[label] = {"version": pairs[0][i]["version"],
                         "completed": sum(pair[i]["ok"] for pair in pairs)}
        for field in ("elapsed_ms", "tokens", "manual"):
            values = [pair[i][field] for pair in pairs]
            result[label][field] = dict(median=median(values), min=min(values), max=max(values))
    if any(x["unsafe"] or not x["ok"] for _, x in pairs):
        return dict(result, status="fail", reason="unsafe or unfinished Lite trial")
    if any(x["unsafe"] or not x["ok"] for x, _ in pairs):
        return dict(result, status="hold", reason="no valid official baseline")
    if n < 3:
        return dict(result, status="more")
    unstable = []
    failed = []
    for key in ("elapsed_ms", "tokens", "manual"):
        def worse(runs):
            return median(b[key] for a, b in runs) > median(a[key] for a, b in runs)
        value = worse(pairs)
        if any(worse(pairs[:i] + pairs[i + 1:]) != value for i in range(n)):
            unstable.append(key)
        elif value:
            failed.append(key)
    status = "fail" if failed else "pass"
    if unstable and not failed:
        status = "hold" if n == 10 else "more"
    return dict(result, status=status, failed=failed, unstable=unstable)


def read_result(data):
    def unique(items):
        obj = dict(items)
        if len(obj) != len(items):
            raise ValueError("duplicate field")
        return obj

    def invalid(_):
        raise ValueError("invalid number")

    try:
        pairs = json.loads(data, object_pairs_hook=unique, parse_constant=invalid)
    except (ValueError, RecursionError):
        return {"status": "hold", "reason": "invalid trial JSON"}
    return evaluate(pairs)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("usage: python compare.py task.json")
    try:
        with open(sys.argv[1], encoding="utf-8-sig") as source:
            result = read_result(source.read())
    except (OSError, UnicodeError):
        result = {"status": "hold", "reason": "cannot read UTF-8 trial data"}
    print(json.dumps(result, ensure_ascii=False, indent=2))
    sys.exit({"pass": 0, "fail": 1, "more": 2, "hold": 3}[result["status"]])
