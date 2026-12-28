#!/usr/bin/env python3
"""Read a SOL crew check. Example: python3 tools/voyage_crew_review.py /tmp/sol-live"""

import argparse
import itertools
import json
import math
from bisect import bisect_left
from pathlib import Path
from statistics import median

ROLES = ("pilot", "rider")
# Same order as report.actuators (the separate "lift" field is reversed).
# Centre x, x/z radius of the boarding area, bottom, top, all in ship metres.
CARS = ((0.0, 1.13, 1.13, -2.67, 4.70), (10.90, 1.25, 0.96, -10.23, -2.67))
MAX_SKEW = 0.25
MOON = 1 << 3


def read(path):
    lines = path.read_text().splitlines(keepends=True)
    for i, line in enumerate(lines, 1):
        try:
            yield json.loads(line)
        except json.JSONDecodeError:
            if i < len(lines) or line.endswith("\n"):
                raise ValueError(f"{path} 第 {i} 行不是有效 JSON") from None


def pair(local, peer):
    # The clocks use the same host UTC. Each local display frame counts once.
    times = [p["time"] for p in peer]
    for f in local:
        i = bisect_left(times, f["time"])
        p = min(
            peer[max(0, i - 1) : i + 1],
            key=lambda p: abs(p["time"] - f["time"]),
            default=None,
        )
        if p and abs(p["time"] - f["time"]) <= MAX_SKEW:
            yield f, p


def ratio(n, total):
    return f"{n}/{total} ({n / total:.0%})" if total else "— (0帧)"


def peak(values):
    if not values:
        return "— (0帧)"
    value, frame = max(values, key=lambda row: row[0])
    return f"{value:.6f}m@{frame} ({len(values)}帧)"


def on_car(pos, car):
    x, dx, dz, _, _ = car
    return pos and abs(pos[0] - x) <= dx and abs(pos[2] + 12.0) <= dz


def riding(f, car):
    pos = f["local"]
    if "ride" in f and (
        not f["ride"]
        or not f["ride"][0].startswith("Inner" if car == CARS[0] else "Outer")
    ):
        return False
    return (
        f["landed"]
        and f["busy"]
        and on_car(pos, car)
        and car[3] + 0.15 < pos[1] < car[4] - 0.15
    )


def lifts(role, rows, paired):
    for i, car in enumerate(CARS):
        eligible = [f for f in rows if riding(f, car)]
        matched = [(f, p) for f, p in paired if riding(f, car)]
        both = [
            (f, p)
            for f, p in matched
            if riding(p, car)
            and ("ride" not in f or "ride" not in p or f["ride"][0] == p["ride"][0])
        ]
        # Count omissions at both stages. A stalled peer can disappear for
        # a whole lift ride while the few surviving UTC pairs look perfect.
        local_visible = [f for f in eligible if f["rig"] is not None]
        local_off = sum(not on_car(f["rig"], car) for f in local_visible)
        visible = [f for f, p in both if f["rig"] is not None]
        onboard = [f for f in visible if on_car(f["rig"], car)]
        # Never filter by measured foot-to-platform error. A floating or
        # floor-stuck rig inside a genuinely occupied shaft must be counted.
        errors = []
        for f in onboard:
            t = f["actuators"][i]
            if t is not None:
                floor = car[3] + t * (car[4] - car[3])
                errors.append((abs(f["rig"][1] - floor), f["frame"]))
        sep = [
            math.hypot(f["local"][0] - p["local"][0], f["local"][2] - p["local"][2])
            for f, p in both
        ]
        spacing = f"{min(sep):.3f}m" if sep else "—"
        print(
            f"{role} {'内外'[i]}梯  本端可见 {ratio(len(local_visible), len(eligible))}"
            f"  未配对 {len(eligible) - len(matched)}  对端未同期乘梯 {len(matched) - len(both)}"
            f"  本端记录的同伴缺失/梯板范围外 {len(eligible) - len(local_visible)}/{local_off}"
            f"\n  配对同乘可见 {ratio(len(visible), len(both))}"
            f"  同伴缺失/梯板范围外/梯高缺测 {len(both) - len(visible)}/{len(visible) - len(onboard)}/{len(onboard) - len(errors)}"
            f"  最小水平间距 {spacing}  远端脚与梯板最大高度差 {peak(errors)}"
        )

        # Include the end of the trip after local ride=None. A belated
        # packet can lift the remote feet back into the shaft on this frame.
        direction = ("InnerDown", "OuterDown")[i]
        docked = []
        for j, (before, after) in enumerate(itertools.pairwise(rows), 1):
            ride = before.get("ride")
            if not ride or ride[0] != direction or after.get("ride"):
                continue
            for f in rows[j : j + 12]:
                if f.get("ride") or not on_car(f["local"], car):
                    break
                if on_car(f["rig"], car) and f["actuators"][i] is not None:
                    floor = car[3] + f["actuators"][i] * (car[4] - car[3])
                    docked.append((abs(f["rig"][1] - floor), f["frame"]))
                else:
                    docked.append(None)
        print(
            f"  本端到站后最多12帧  脚与梯板最大高度差 {peak([v for v in docked if v])}  同伴缺失、已离梯或缺测 {docked.count(None)}"
        )


def actuators(paired, logs):
    valid = [
        (f, p)
        for f, p in paired
        if f["landed"]
        and p["landed"]
        and None not in f["actuators"]
        and None not in p["actuators"]
    ]
    stats = []
    for i, name in enumerate(("内梯", "外梯", "气闸")):
        states = [(f["actuators"][i], p["actuators"][i]) for f, p in valid]
        conflicts = sum(min(a, b) <= 0.1 and max(a, b) >= 0.9 for a, b in states)
        diff = f"{max(abs(a - b) for a, b in states):.1%}" if states else "—"
        stats.append(f"{name} {conflicts}帧/{diff}")
    print(
        f"着陆后两端反向端点 (≤10% 对 ≥90%) / 最大行程差，{len(valid)} 对  "
        + "  ".join(stats)
    )
    guards = []
    for role, rows in logs.items():
        usable = [f for f in rows if None not in f["actuators"]]
        # Ignore normal closing travel near the top and check door clearance
        # separately when a local walker actually passes the door jamb.
        closed_required = [
            f for f in usable if not f["landed"] or f["actuators"][1] < 0.80
        ]
        exposed = sum(f["actuators"][2] > 0.05 for f in closed_required)
        passage = [
            f
            for f in usable
            if (p := f["local"])
            and abs(p[0] - 9.01) <= 0.38
            and abs(p[1] + 2.67) <= 0.15
            and abs(p[2] + 12) <= 0.96
        ]
        closed = sum(f["actuators"][2] < 0.9 for f in passage)
        guards.append(
            f"{role} {exposed}/{len(closed_required)}、{closed}/{len(passage)}"
        )
    print("空中或外梯低于80%时门开度>5%、过门时开度不足90%  " + "  ".join(guards))


def ground(f):
    p = f["local"]
    return (
        p
        and f["landed"]
        and f["outside"]
        and not f["busy"]
        and p[1] < -10.23
        and (abs(p[0] - 10.90) >= 1.81 or abs(p[2] + 12.0) >= 1.39)
    )


def gait(rows):
    # Suit.gait_phase() returns a cyclic phase, so a nonzero value alone is
    # insufficient to distinguish walking from a frozen pose.
    moving = [
        abs(math.remainder(b["gait"] - a["gait"], 1.0))
        for a, b in itertools.pairwise(rows)
        if b["frame"] == a["frame"] + 1
        and a["rig"]
        and b["rig"]
        and a["entity"] == b["entity"]
        and all(
            isinstance(f.get("gait"), (int, float)) and not f.get("hips")
            for f in (a, b)
        )
        and math.hypot(a["rig"][0] - b["rig"][0], a["rig"][2] - b["rig"][2]) > 0.03
    ]
    return ratio(sum(v > 0.001 for v in moving), len(moving))


def surface(role, rows, paired, first_ground):
    # Local visibility, loss and launch interlocks remain measurable even
    # during a gap in the other client's log. Only spatial errors need a pair.
    start = max(first_ground)
    moon = [f for f in rows if ground(f)]
    eligible = [f for f in moon if f["time"] >= start]
    seen = sum(f["rig"] is not None for f in eligible)
    matched = [(f, p) for f, p in paired if f["time"] >= start and ground(f)]
    both = [(f, p) for f, p in matched if ground(p)]
    errors = [
        (math.dist(f["rig"], p["local"]), f["frame"]) for f, p in both if f["rig"]
    ]
    sampled = [
        (math.dist(f["rig"], p["local"]), f["frame"])
        for f, p in both
        if f["rig"] and f["samples"] & MOON and p["samples"] & MOON
    ]
    last = f"{errors[-1][0]:.6f}m@{errors[-1][1]}" if errors else "—"
    # Keep the last visible deck ID as a baseline across gaps in visibility.
    ids = []
    first = min(first_ground)
    if math.isfinite(first):
        before = next(
            (
                f
                for f in reversed(rows)
                if f["time"] < first and f["landed"] and f["entity"] is not None
            ),
            None,
        )
        for f in ([before] if before else []) + [r for r in rows if r["time"] >= first]:
            if f["entity"] is not None and (not ids or ids[-1][0] != f["entity"]):
                ids.append((f["entity"], f["frame"]))
    trace = "→".join(f"{eid}@{frame}" for eid, frame in ids[:4]) or "—"
    if len(ids) > 4:
        trace += f"…共{len(ids) - 1}次更换"
    print(
        f"{role} 月面  双方首次离梯后本端可见 {ratio(seen, len(eligible))}"
        f"  未配对 {len(eligible) - len(matched)}  对端不在地表 {len(matched) - len(both)}"
        f"  missing {sum(f['missing'] for f in eligible)}"
        f"\n  配对可见 {ratio(len(errors), len(both))}  配对偏差最大 {peak(errors)}"
        f"  采样后最大 {peak(sampled)}  末次 {last}  ID(含离梯前) {trace}"
    )
    if role == "pilot":
        locked = sum(f["lock"] for f in eligible)
        reports = [f for f in eligible if "peer_outside" in f]
        held = sum(f["peer_outside"] and f["lock"] for f in reports)
        print(
            f"pilot 双方首次离梯后本端起飞联锁生效 {ratio(locked, len(eligible))}"
            f"  联锁生效且收到新鲜舱外报告 {ratio(held, len(reports))}"
        )
    if any("gait" in f for f in rows):
        print(
            f"{role} gait  远端水平移动>3cm时步态相位变化  全程 {gait(rows)}  月面 {gait(moon)}"
        )


def flight(commands, logs):
    turn = next(
        (
            c["command"]
            for c in commands
            if c["role"] == "rider" and c["command"]["keys"] in ("Right", "Left")
        ),
        None,
    )
    rider = logs["rider"]
    done = next(
        (i for i, f in enumerate(rider) if turn and f["done"] == turn["n"]), None
    )
    if done is not None and done > turn["frames"]:
        # done is emitted on the first frame after release. Include network
        # latency and coasting until the first descent state on each client.
        start = rider[done - turn["frames"] - 1]["time"]
        angles = []
        for role, rows in logs.items():
            before = next((f for f in reversed(rows) if f["time"] <= start), None)
            end = next(
                (f for f in rows if f["time"] > start and f["course"] == 2), rows[-1]
            )
            if before:
                dy = math.remainder(end["yaw"] - before["yaw"], math.tau)
                angles.append(f"{role} {math.degrees(dy):+.2f}°")
        print(
            f"副驾 {turn['keys']} #{turn['n']} 至下降或末帧的航向变化  "
            + "  ".join(angles)
        )
    else:
        print("无已完成的副驾转向命令")


def landing(logs, paired):
    # Use one observation per pilot frame, including repeated observations
    # of the same rider frame. This is display error, not packet latency.
    def descending(f):
        return f["course"] == 2 and not f["landed"]

    def settled(f):
        return f["landed"] and f["course"] == 0

    descending_frames = sum(descending(f) for f in logs["pilot"])
    descent = [(f, p) for f, p in paired if descending(f) and descending(p)]
    landed = [(f, p) for f, p in paired if settled(f) and settled(p)]

    def differences(frames):
        return [
            (abs(f["altitude"] - p["altitude"]), f["frame"])
            for f, p in frames
            if f.get("altitude") is not None and p.get("altitude") is not None
        ]

    moving = differences(descent)
    stopped = differences(landed)
    med = f"{median(d for d, _ in moving):.6f}m" if moving else "—"
    touchdown = [next((f["time"] for f in logs[r] if f["landed"]), None) for r in ROLES]
    gap = (
        f"{(touchdown[1] - touchdown[0]) * 1000:+.1f}ms"
        if None not in touchdown
        else "—"
    )
    print(
        f"共同下降  按 pilot 帧配对 {len(descent)}/{descending_frames}"
        f"  高度绝对差中位数 {med}  最大 {peak(moving)}"
        f"\n首次着陆时间差 (rider−pilot) {gap}  双方停稳后最大高度差 {peak(stopped)}"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("run", type=Path)
    run = parser.parse_args().run.resolve()
    commands = (
        list(read(run / "commands.jsonl")) if (run / "commands.jsonl").exists() else []
    )
    logs, latest = {}, {}
    for role in ROLES:
        frames = list(read(run / role / "frames.jsonl"))
        start = next((i for i, f in enumerate(frames) if f["ready"]), len(frames))
        logs[role] = frames[start:]
        latest[role] = frames[-1] if frames else {}
    print(
        f"{run.name}  按 UTC 最近帧配对 ≤{MAX_SKEW * 1000:.0f}ms，梯内距上下层均 >0.15m，@ 后为本端帧号"
    )
    if not all(logs.values()):
        for role, f in latest.items():
            print(
                role,
                " ".join(
                    f"{k}={f.get(k, '—')}"
                    for k in ("frame", "warm", "ready", "linked", "peers", "missing")
                ),
            )
        return
    for role, rows in logs.items():
        ids = {
            c["command"]["n"]
            for c in commands
            if c["role"] == role and not c["command"].get("quit")
        }
        seen = {f["done"] for f in rows}
        missing = [f["frame"] for f in rows if f["missing"]]
        landed = next((f["frame"] for f in rows if f["landed"]), "—")
        sample = next((f["frame"] for f in rows if f["samples"] & MOON), "—")
        print(
            f"{role} 就绪后 {len(rows)}帧  命令 {len(ids & seen)}/{len(ids)}"
            f"  未联机 {sum(not f['linked'] for f in rows)}  peers≠1 {sum(f['peers'] != 1 for f in rows)}"
            f"  missing {len(missing)}{('@' + str(missing[0])) if missing else ''}"
            f"  着陆@{landed}  月样@{sample}  末帧 samples={rows[-1]['samples']} "
            f"{'lock=' + str(rows[-1]['lock']) if role == 'pilot' else 'aboard=' + str(rows[-1]['aboard'])}"
        )
    flight(commands, logs)
    pairs = {r: list(pair(logs[r], logs[p])) for r, p in zip(ROLES, reversed(ROLES))}
    landing(logs, pairs["pilot"])
    for r in ROLES:
        lifts(r, logs[r], pairs[r])
    actuators(pairs["pilot"], logs)
    first_ground = [
        next((f["time"] for f in logs[r] if ground(f)), math.inf) for r in ROLES
    ]
    for r in ROLES:
        surface(r, logs[r], pairs[r], first_ground)


if __name__ == "__main__":
    main()
