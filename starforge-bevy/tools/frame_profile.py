"""Summarize Starforge --frame-profile logs using only Python's standard library."""
import argparse
import json
import math
from collections import defaultdict
from pathlib import Path


def read_samples(path):
    # The Windows launcher writes UTF-8 via cmd.exe. Ignore unrelated log text.
    with path.open(encoding="utf-8", errors="replace") as log:
        for line in log:
            _, marker, data = line.partition("SF_PROFILE ")
            if marker:
                try:
                    sample = json.loads(data)
                except json.JSONDecodeError:
                    continue  # interrupted final line
                if isinstance(sample, dict) and sample.get("kind") in ("main", "render", "gpu"):
                    yield sample


def percentile(values, q):
    return values[max(0, math.ceil(q * len(values)) - 1)]


def phase(row):
    if row["state"] != "Playing":
        return row["state"]
    if row["mode"] != "Planet":
        return str(row["mode"])
    if not row["lod"] or not row["chunks"]:
        return "unknown"
    covered, distance, _ = row["chunks"]
    _, queued, generated = row["lod"]
    if covered < distance or row["jobs"] or queued or generated:
        return "ground_streaming"
    return "ground_idle"


def solar_groups(samples):
    """Group by the most recent ground frame. Drop 2s after transitions
    to reduce contamination from delayed GPU measurements.
    """
    current = None
    since = 0
    for row in samples:
        if row["kind"] == "main":
            f = row.get("daylight")
            label = None
            if row.get("mode") == "Planet" and row["state"] == "Playing" and f is not None:
                if f >= 0.75 or f <= 0.25:
                    label = ("day/" if f >= 0.75 else "night/") + phase(row)
            if current != label:
                since = row["t"]
                current = label
        if current and row["t"] >= since + 2:
            yield current, row


def report(samples, start, end, solar=False):
    series = defaultdict(lambda: defaultdict(list))
    prior = None
    phases = defaultdict(int)
    rows = solar_groups(samples) if solar else (("", r) for r in samples)
    for group, row in rows:
        kind = row["kind"]
        use = start <= row["t"] < end
        label = kind
        if kind == "main":
            current = phase(row)
            if use:
                phases[current] += 1
            # A first-to-first interval straddling a phase change is ambiguous.
            if not solar and current != prior:
                row["ms"].pop("interval", None)
            prior = current
            label = "main/" + current
        if use:
            if solar:
                label = group + "/" + kind
            for name, value in row["ms"].items():
                if isinstance(value, (int, float)) and math.isfinite(value) and value >= 0:
                    series[label][name].append(value)
    if not series:
        raise SystemExit("No SF_PROFILE samples in the selected window.")
    print("Main frame counts", dict(phases))
    print("Milliseconds, nearest rank. GPU times are delayed. Do not sum rows.")
    for kind, metrics in sorted(series.items()):
        print(f"\n[{kind}]")
        print(f"{'window':36} {'n':>7} {'p50':>10} {'p95':>10} {'p99':>10}")
        for name, values in sorted(metrics.items()):
            values.sort()
            ps = [percentile(values, p) for p in (0.50, 0.95, 0.99)]
            print(f"{name:36} {len(values):7d}" + "".join(f" {p:10.3f}" for p in ps))
            if name == "interval":
                print("  intervals >33.33 ms", sum(t > 1000 / 30 for t in values))
    if not any(label.split("/")[-1] == "gpu" for label in series):
        print("GPU timestamps unavailable in this window.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    parser.add_argument("--start", type=float, default=0, help="seconds since profiler init")
    parser.add_argument("--end", type=float, default=math.inf, help="exclusive end in seconds")
    parser.add_argument("--solar", action="store_true", help="group ground samples by daylight and streaming activity")
    args = parser.parse_args()
    report(read_samples(args.log), args.start, args.end, args.solar)
