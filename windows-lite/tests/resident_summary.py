"""Report the median of launch medians, without letting long runs dominate."""
import argparse
import csv
import json
from collections import defaultdict
from statistics import median
from math import isfinite

FIELDS = ("Dedicated", "Gui", "Cli", "Others", "Commit", "ReadyMs")


def read_value(row, name):
    number = float(row[name])
    if not isfinite(number) or number < 0:
        raise ValueError(f"invalid {name}")
    return number


def summarize(rows, rounds=5, *, legacy_frame=False):
    samples = defaultdict(list)
    excluded = defaultdict(int)
    for row in rows:
        key = row["Build"], int(row["Run"])
        if row.get("HistoryFrame", str(legacy_frame)) != "True":
            raise ValueError("history frame not confirmed")
        if any(row[field] != "False" for field in ("Home", "Small", "KeepHeap")):
            raise ValueError("different window or heap conditions")
        if (row["BuildRunning"] != "False" or row["Missing"] != "0"
                or not 15 <= read_value(row, "FromFrameSec") <= 75):
            excluded[key] += 1
            continue
        if int(row["Processes"]) < 2:
            raise ValueError("incomplete process tree")
        sample = {k: read_value(row, k) for k in FIELDS if k != "Others"}
        sample["at"] = read_value(row, "FromFrameSec")
        sample["Others"] = sample["Dedicated"] - sample["Gui"] - sample["Cli"]
        if (sample["Others"] < -0.02 or not sample["Gui"] or not sample["ReadyMs"]
                or not sample["Cli"] or sample["Commit"] < sample["Dedicated"]):
            raise ValueError("inconsistent counters")
        samples[key].append(sample)

    result = {}
    builds = {item[0] for item in set(samples) | set(excluded)}
    if not builds:
        raise ValueError("empty measurement")
    for name in sorted(builds):
        runs = []
        for i in range(1, rounds+1):
            values = samples.get((name, i))
            if not values:
                raise ValueError(f"no usable data for {name} launch {i}")
            if len(set(m["ReadyMs"] for m in values)) != 1:
                raise ValueError("mixed launches")
            times = [m["at"] for m in values]
            if (len(times) < 5 or times != sorted(set(times)) or
                    times[0] > 30 or times[-1] < 60):
                raise ValueError("incomplete or duplicated sampling interval")
            runs.append(dict(launch=i, n=len(values), excluded=excluded[name,i],
                             **{k:median(v[k] for v in values) for k in FIELDS}))
        if any(build == name and not 1 <= i <= rounds for build,i in set(samples) | set(excluded)):
            raise ValueError("unexpected launch")
        medians = {k: median(row[k] for row in runs) for k in FIELDS}
        result[name] = dict(runs=runs, median=medians, excess_mib=medians["Dedicated"]-53)
    return result


if __name__ == "__main__":
    args = argparse.ArgumentParser()
    args.add_argument("csv")
    args.add_argument("--legacy-frame", action="store_true",
                      help="Only for earlier CSVs with independently confirmed -RequireHistoryFrame")
    args.add_argument("--rounds", type=int, default=5, choices=range(1,11))
    params = args.parse_args()
    with open(params.csv, encoding="utf-8-sig", newline="") as data:
        print(json.dumps(summarize(csv.DictReader(data), params.rounds,
                                   legacy_frame=params.legacy_frame), indent=2))
