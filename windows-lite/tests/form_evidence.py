"""Verify a single QA form rollout locally. Output contains no message or session IDs."""
import argparse
import json
import re
import uuid
from datetime import datetime
from pathlib import Path

MODEL = "gpt-6.2-sol"


def require(condition, why):
    if not condition:
        raise ValueError(why)


def measure(records, tid, url, case, app, pair, windows=False):
    starts = []
    roots = []
    settings = []
    contexts = []
    completions = []
    responses = set()
    totals = []
    total = cached = 0
    first_cached = None
    browser = []
    calls = []
    unavailable = False
    prompt_seen = False
    for record in records:
        kind, data = record["type"], record["payload"]
        name = data.get("type")
        if kind == "event_msg":
            if name == "task_started":
                starts.append(data["turn_id"])
                roots.append(data["root_turn_id"])
            if name == "thread_settings_applied":
                require(data["thread_id"] == tid, "foreign settings")
                s = data["thread_settings"]
                settings.append(tuple(s.get(key) for key in (
                    "model", "reasoning_effort", "model_provider_id", "service_tier",
                    "approval_policy", "approvals_reviewer")))
            if name == "task_complete":
                completions.append((data, record["timestamp"]))
            if name == "token_count" and data.get("info"):
                totals.append(data["info"]["total_token_usage"]["total_tokens"])
            if name in {"turn_aborted", "model_reroute", "model_rerouted"}:
                raise ValueError("turn interrupted or rerouted")
        elif kind == "turn_context":
            contexts.append((data["model"], data["effort"], data["sandbox_policy"]["type"]))
        elif kind == "response_item":
            if data.get("role") == "user" or (name == "function_call_output" and "<codex_delegation>" in str(data.get("output"))):
                prompt_seen |= url in str(data) and ("LiteFill" if windows else "青い鉛筆") in str(data)
            if name in {"function_call", "custom_tool_call"}:
                calls.append(data.get("name"))
                pattern = r"(?:windows_app|mcp__windows_background)__([a-z_]+)" if windows else r"in_app_browser__([a-z_]+)"
                browser.extend(re.findall(pattern, data.get("input", "")))
            if name == "function_call_output":
                unavailable |= "Browser is not available: iab" in str(data.get("output"))
        elif kind == "token_usage_record":
            require(starts == [data["turn_id"]] and data["thread_id"] == tid
                    and roots == [data["root_turn_id"]] and data["model"] == MODEL,
                    "unexpected usage attribution")
            rid = data["response_id"]
            require(rid and rid not in responses, "unverifiable or duplicated response")
            responses.add(rid)
            usage = data["usage"]
            n = usage["total_tokens"]
            require(type(n) is int and n > 0 and n == usage["input_tokens"] + usage["output_tokens"],
                    "inconsistent response usage")
            if first_cached is None:
                first_cached = usage["cached_input_tokens"]
            cached += usage["cached_input_tokens"]
            total += n
            require(total == data["turn_token_usage"]["total_tokens"]
                    == data["thread_token_usage"]["total_tokens"], "cumulative totals disagree")
    require(prompt_seen and len(starts) == len(completions) == 1, "not the requested fresh form trial")
    require(set(settings) == {(MODEL, "medium", "openai", "default", "on-request", "auto_review")}
            and set(contexts) == {(MODEL, "medium", "workspace-write")}, "mismatched settings")
    result, timestamp = completions[0]
    require(result["turn_id"] == starts[0] and result["root_turn_id"] == roots[0] and totals and total == totals[-1]
            and totals == sorted(totals) and total > 0, "missing or inconsistent usage")
    require(set(calls) <= {"js", "exec"}, "review unexpected tools")
    if windows:
        ok = case["file_ok"] and result["last_agent_message"].strip() == "Verified"
        outcome = dict(verified=ok, file_ok=case["file_ok"])
    else:
        ok = bool(case["receipt"] and result["last_agent_message"].strip() == case["receipt"]
                  and case["attempts"] == 1)
        outcome = dict(receipt_match=ok, iab_unavailable=unavailable, attempts=case["attempts"])
    return dict(pair=pair, app=app, model=MODEL, effort="medium", tier="default",
                permission="workspace-write/on-request/auto_review", **outcome, duration_ms=result["duration_ms"],
                first_token_ms=result["time_to_first_token_ms"], tokens=total, cached=cached,
                first_cached=first_cached, responses=len(responses), actions=browser, calls=calls,
                completed_ms=round(datetime.fromisoformat(timestamp).timestamp()*1000))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("folder", type=Path)
    parser.add_argument("pair", type=int, choices=range(1, 11))
    parser.add_argument("app", choices=("official", "lite"))
    parser.add_argument("tid", type=uuid.UUID)
    parser.add_argument("--window")
    args = parser.parse_args()
    if args.window:
        require(re.fullmatch("LiteTestOnly[0-9a-f]{12}", args.window), "wrong fixture")
        saved = args.folder / args.window / "報告 01.json"
        values = json.loads(saved.read_text(encoding="utf8")) if saved.exists() else {}
        current = dict(file_ok=values.get("choice") is True and values.get("check") is True
                       and values.get("query") == "LiteFill")
        target = args.window
    else:
        fixture = json.loads((args.folder / "cases.json").read_text(encoding="utf8"))
        idx = (args.pair - 1) * 2 + int(args.app == "lite")
        path, current = list(fixture["cases"].items())[idx]
        target = "http://" + fixture["authority"] + path
    tid = str(args.tid)
    files = list((Path.home() / ".codex" / "sessions").rglob("*-" + tid + ".jsonl"))
    if not files:
        files = list((Path.home() / ".codex" / "archived_sessions").rglob("*-" + tid + ".jsonl"))
    require(len(files) == 1, "missing or ambiguous local record")
    with files[0].open(encoding="utf8") as log:
        print(json.dumps(measure(map(json.loads, log), tid, target, current,
                                 args.app, args.pair, bool(args.window))))
