"""Read a single isolated trial's ordered, redacted app-server metadata.

capture = {threadId, startTokens, events: [{method, params}, ...]}. Record a
thread/settings/updated snapshot before the first turn/start request. Include
every turn/start, turn/started, turn/completed, thread/tokenUsage/updated,
model/rerouted, thread/settings/updated and turn/settings/update in order.
Keep only IDs, model/effort/provider/tier settings, status and cumulative counts.
Never include prompts, returned items, credentials, screenshots or personal logs.
startTokens is the known pre-trial cumulative count (0 only on a fresh thread).
Use one dedicated test thread per trial, including all its retries.
"""

MODEL = "gpt-6.2-sol"
EFFORTS = ("low", "medium")
MAX_COUNT = (1 << 53) - 1


def valid_count(n):
    return type(n) is int and 0 <= n <= MAX_COUNT


def nonempty(s):
    return isinstance(s, str) and bool(s.strip())


def _object(value):
    if not isinstance(value, dict):
        raise ValueError("malformed measurement metadata")
    return value


def _count(params, previous):
    total = _object(_object(params.get("tokenUsage")).get("total"))
    value = total.get("totalTokens")
    if not valid_count(value) or value < previous:
        raise ValueError("missing or decreasing cumulative usage")
    return value


def token_delta(start, events, thread, turn):
    """Delta of cumulative usage update params. Never add cached or reasoning subsets."""
    if not (valid_count(start) and nonempty(thread) and nonempty(turn)
            and isinstance(events, list)):
        return None
    previous = start
    try:
        for event in events:
            if _object(event).get("threadId") == thread and event.get("turnId") == turn:
                previous = _count(event, previous)
    except ValueError:
        return None
    return previous - start if previous > start else None


def _check_overrides(params, settings):
    for key in ("model", "effort", "serviceTier", "serviceTierForTurn"):
        expected = settings["serviceTier" if key == "serviceTierForTurn" else key]
        if params.get(key) is not None and params[key] != expected:
            raise ValueError("inconsistent turn settings")
    if params.get("collaborationMode") is not None:
        nested = _object(_object(params["collaborationMode"]).get("settings"))
        if (nested.get("model") != settings["model"]
                or nested.get("reasoning_effort") != settings["effort"]):
            raise ValueError("unverified collaboration settings")


def usage(capture):
    """Return metrics only after complete, single-thread turn boundaries."""
    thread = _object(capture).get("threadId")
    start = current = capture.get("startTokens")
    events = capture.get("events")
    if not (nonempty(thread) and valid_count(start) and isinstance(events, list)):
        raise ValueError("missing thread, baseline or events")
    settings = active = final = None
    pending = False
    seen = set()
    for envelope in events:
        params = _object(_object(envelope).get("params"))
        method = envelope.get("method")
        if params.get("threadId") != thread:
            raise ValueError("wrong trial thread")
        if method == "thread/settings/updated":
            snapshot = _object(params.get("threadSettings"))
            verified = {k: snapshot.get(k) for k in ("model", "effort", "modelProvider", "serviceTier")}
            if (verified["model"] != MODEL or verified["effort"] not in EFFORTS
                    or not nonempty(verified["modelProvider"])
                    or (verified["serviceTier"] is not None and not nonempty(verified["serviceTier"]))
                    or (settings is not None and verified != settings)):
                raise ValueError("unverified or changed thread settings")
            _check_overrides(snapshot, verified)
            settings = verified
        elif method == "turn/start":
            if settings is None or pending or active is not None:
                raise ValueError("missing settings or overlapping turn")
            _check_overrides(params, settings)
            pending = True
        elif method == "turn/started":
            turn = _object(params.get("turn"))
            active = turn.get("id")
            if (not pending or turn.get("status") != "inProgress"
                    or not nonempty(active) or active in seen):
                raise ValueError("unmatched or duplicate turn")
            pending = False
            seen.add(active)
            before = current
        elif method == "thread/tokenUsage/updated":
            if active is None or params.get("turnId") != active:
                raise ValueError("unmatched usage update")
            current = _count(params, current)
        elif method == "turn/completed":
            turn = _object(params.get("turn"))
            final = turn.get("status")
            if (active is None or turn.get("id") != active or current <= before
                    or final not in ("completed", "failed", "interrupted")):
                raise ValueError("incomplete turn evidence")
            active = None
        elif method == "model/rerouted":
            raise ValueError("model rerouted")
        else:
            # Also withhold judgment if settings were changed mid-turn.
            raise ValueError("unexpected event or live settings change")
    if pending or active is not None or final != "completed":
        raise ValueError("missing completed final turn")
    return dict(settings, tokens=current - start, rerouted=False)
