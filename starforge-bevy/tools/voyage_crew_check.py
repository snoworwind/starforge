#!/usr/bin/env python3
"""Drive a Moon sortie through two running clients. Use a fresh --out per run."""

import argparse
import heapq
import json
import math
import os
import queue
import random
import select
import socket
import subprocess
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PILOT, RIDER = ROLES = ("pilot", "rider")
MOON = 1 << 3


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


class Pair:
    """Clients advance independently. Wait for acknowledgments from each clock."""

    def __init__(self, game, out, capture=True, impaired=False):
        self.impaired = impaired
        self.closed = threading.Event()
        self.capture = capture and not impaired
        self.game = Path(game).resolve()
        self.out = Path(out).resolve()
        self.events = queue.Queue()
        self.procs = {}
        self.readers = []
        self.state = {}
        self.n = 0
        self.shots = {}
        self.started = False

    def __enter__(self):
        self.out.mkdir(parents=True, exist_ok=True)
        check(not any(self.out.iterdir()), f"Expected an empty directory: {self.out}")
        try:
            if self.impaired:
                (self.out / "relay" / RIDER).mkdir(parents=True)
                worker = threading.Thread(target=self.relay)
                worker.start()
                self.readers.append(worker)
            for role in ROLES:
                folder = self.out / role
                folder.mkdir()
                if self.capture:
                    (folder / "capture").touch()
                saves = self.out / (role + "-save")
                saves.mkdir()
                env = dict(
                    os.environ,
                    STARFORGE_SAVES_DIR=str(saves),
                    STARFORGE_ASSET_DIR=str(ROOT / "assets"),
                )
                game_dir = (
                    self.out / "relay" / role
                    if self.impaired and role == RIDER
                    else folder
                )
                proc = subprocess.Popen(
                    [self.game, "--crew-check", game_dir, "--no-sun-contact"],
                    cwd=ROOT,
                    env=env,
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT,
                    text=True,
                    encoding="utf-8",
                    errors="replace",
                    bufsize=1,
                )
                self.procs[role] = proc
                reader = threading.Thread(target=self.read, args=(role, proc))
                reader.start()
                self.readers.append(reader)
        except BaseException:
            self.stop()
            raise
        return self

    def relay(self):
        """Delay/drop opaque datagrams between the two loopback clients only."""
        rng = random.Random(47)
        queued = []
        count = dropped = 0
        try:
            with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as wire:
                wire.bind(("127.0.0.1", 0))
                # Each process waits for the other's startup marker beside
                # its dock. Forward only those markers across the two roots.
                pilot = self.out / PILOT / "warm"
                rider = self.out / "relay" / RIDER / "warm"
                while not self.closed.wait(0.01):
                    if pilot.is_file() and rider.is_file():
                        (self.out / "relay" / PILOT).mkdir()
                        (self.out / "relay" / PILOT / "warm").touch()
                        (self.out / RIDER / "warm").touch()
                        break
                else:
                    return
                dock = self.out / "dock"
                while not self.closed.wait(0.01):
                    if dock.is_file() and len(info := dock.read_text().split()) == 2:
                        break
                else:
                    return
                address, code = info
                ip, port = address.rsplit(":", 1)
                check(ip == "127.0.0.1" and len(code) == 6, "Expected loopback pilot")
                host = (ip, int(port))
                guest = None
                route = self.out / "relay" / "dock"
                route.write_text(f"127.0.0.1:{wire.getsockname()[1]} {code}")
                while not self.closed.is_set():
                    now = time.monotonic()
                    while queued and queued[0][0] <= now:
                        _, _, data, target = heapq.heappop(queued)
                        wire.sendto(data, target)
                    delay = min(0.05, queued[0][0] - now) if queued else 0.05
                    if not select.select([wire], [], [], delay)[0]:
                        continue
                    data, source = wire.recvfrom(65535)
                    if source[0] != "127.0.0.1":
                        continue
                    if guest is None and source != host:
                        guest = source
                    if source not in (guest, host) or guest is None:
                        continue
                    target = guest if source == host else host
                    count += 1
                    if rng.random() < 0.05:
                        dropped += 1
                        continue
                    due = time.monotonic() + rng.uniform(0.055, 0.095)
                    heapq.heappush(queued, (due, count, data, target))
        except (OSError, RuntimeError, ValueError) as exc:
            self.events.put(("relay", exc))
        finally:
            self.network = {
                "seed": 47,
                "one_way_ms": [55, 95],
                "loss": 0.05,
                "received": count,
                "dropped": dropped,
                "queued_at_exit": len(queued),
            }

    def read(self, role, proc):
        folder = self.out / role
        try:
            with (
                proc.stdout,
                (folder / "game.log").open("w", encoding="utf-8", buffering=1) as log,
                (folder / "frames.jsonl").open(
                    "w", encoding="utf-8", buffering=1
                ) as frames,
            ):
                for line in proc.stdout:
                    if line.startswith("SOL_FRAME "):
                        data = line[len("SOL_FRAME ") :]
                        frames.write(data)
                        self.events.put((role, json.loads(data)))
                    else:
                        log.write(line)
        except (OSError, ValueError) as exc:
            self.events.put((role, exc))
        finally:
            self.events.put((role, None))

    def wait(self, label, condition, timeout=200):
        deadline = time.monotonic() + timeout
        while len(self.state) < 2 or not condition(
            self.state[PILOT], self.state[RIDER]
        ):
            try:
                role, data = self.events.get(
                    timeout=max(0, deadline - time.monotonic())
                )
            except queue.Empty:
                raise TimeoutError(f"Timed out waiting for {label}") from None
            if isinstance(data, Exception):
                raise data
            check(
                data is not None, f"{role} stopped during {label}, see {role}/game.log"
            )
            if self.started:
                check(
                    data["linked"] and data["peers"] == 1,
                    f"{role} lost the UDP link during {label}",
                )
                previous = self.state[role].get("ride")
                if previous and previous[0].endswith("Down") and not data["ride"]:
                    check(
                        data["rig"]
                        and data["local"]
                        and abs(data["rig"][1] - data["local"][1]) < 0.03,
                        f"{role} lost the other rider on docking {previous[0]} at frame {data['frame']}",
                    )
            self.state[role] = data

    def send(self, role, keys="", frames=1, look=None, shot=None, quit=False):
        self.n += 1
        cmd = {"n": self.n, "keys": keys, "frames": frames}
        if look is not None:
            cmd["look"] = look
        if shot and self.capture:
            cmd["shot"] = True
            self.shots[f"{role}/{self.n}.png"] = shot
        if quit:
            cmd["quit"] = True
        with (self.out / "commands.jsonl").open("a", encoding="utf-8") as log:
            print(json.dumps({"role": role, "label": shot, "command": cmd}), file=log)
        print(json.dumps(cmd), file=self.procs[role].stdin, flush=True)
        return self.n

    def act(self, roles, keys="", frames=1, **opts):
        if isinstance(roles, str):
            roles = (roles,)
        # A software capture can stall a driver for several seconds.
        # Keep every key hold separate from it. Wait for new live reports
        # before resuming input, without replaying a stale sample.
        check(not keys or not opts.get("shot"), "Capture a stationary input step")
        ids = {r: self.send(r, keys, frames, **opts) for r in roles}
        print(ids, keys or "look", frames, opts, flush=True)
        self.wait(
            f"commands {ids}",
            lambda *_: all(self.state[r]["done"] >= n for r, n in ids.items()),
        )
        if opts.get("shot") and self.capture:
            self.wait(
                "screenshot readback",
                lambda p, r: not p["pending"] and not r["pending"],
            )
            frames_now = {r: self.state[r]["frame"] for r in ROLES}
            self.wait(
                "crew reports after exposure",
                lambda p, r: (
                    not r["missing"]
                    and all(
                        self.state[role]["frame"] >= frames_now[role] + 4
                        for role in ROLES
                    )
                ),
            )

    def stop(self):
        for role, proc in self.procs.items():
            if proc.poll() is None:
                try:
                    self.send(role, quit=True)
                except OSError:
                    proc.terminate()
        for proc in self.procs.values():
            try:
                proc.wait(timeout=12)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
            proc.stdin.close()
        self.closed.set()
        for reader in self.readers:
            reader.join()

    def __exit__(self, error, *_):
        self.stop()
        (self.out / "summary.json").write_text(
            json.dumps(
                {
                    "shots": self.shots,
                    "last": self.state,
                    "relay": getattr(self, "network", None),
                },
                indent=2,
            ),
            encoding="utf-8",
        )
        if error:
            print("Last states:", self.state, flush=True)
            return
        for role, proc in self.procs.items():
            check(proc.returncode == 0, f"{role} exited with status {proc.returncode}")
        for name in self.shots:
            path = self.out / name
            check(path.is_file() and path.stat().st_size > 0, f"Missing capture {name}")


def near(state, target, tolerance=0.35):
    feet = state["local"]
    return feet is not None and math.dist(feet, target) < tolerance


def ready_on_pad(state, outer, height):
    # Match the rectangular call zones in boarding/deck.rs. Two offset
    # riders can both be standing on the plate outside a 70 cm circle.
    if not state["local"]:
        return False
    x, y, z = state["local"]
    cx, rx, rz = (10.90, 1.25, 0.96) if outer else (0, 1.13, 1.13)
    return abs(y - height) < 0.05 and abs(x - cx) <= rx and abs(z + 12) <= rz


def sortie(pair, stage="full"):
    act, wait, state = pair.act, pair.wait, pair.state
    print("Waiting for the invitation, boarding and delegated controls", flush=True)
    wait("both ready", lambda p, r: p["ready"] and r["ready"] and r["aboard"], 480)
    pair.started = True
    act(ROLES, frames=12)
    wait(
        "mutual visibility after boarding",
        lambda p, r: all(s["rig"] is not None and not s["missing"] for s in (p, r)),
    )
    check(
        not state[PILOT]["landed"] and state[PILOT]["altitude"] > 0, "Expected flight"
    )
    check(
        not any(s["samples"] & MOON for s in state.values()),
        "Expected a fresh Moon save",
    )
    act(RIDER, look=[math.pi / 2, -0.1], shot="airlock")
    act(RIDER, "W", 25)
    check(ready_on_pad(state[RIDER], False, -2.67), "Rider missed the inner lift")
    act(RIDER, "E", 9)
    check(state[RIDER]["busy"], "Inner lift did not start")
    act(RIDER, look=[0, 0], shot="ascending")
    wait("bridge", lambda p, r: not r["busy"] and near(r, [0, 4.7, -11.51]))

    # Cross the bridge behind the armrests. Aim at the centre of the seat slab.
    act(RIDER, shot="bridge")
    act(RIDER, "W", 15)
    act(RIDER, "A", 8)
    x, y, z = state[RIDER]["local"]
    dx, dz = x + 2.418, z + 17.84
    look = [math.atan2(dx, dz), math.atan2(5.28 - y - 1.55, math.hypot(dx, dz))]
    act(RIDER, look=look, shot="port-seat")
    act(PILOT, look=[1.65, -0.15])
    act(RIDER, "E", 4)
    wait("seat transition", lambda p, r: p["hips"] is not None and p["hips"] > 0.01)
    act(PILOT, shot="taking-seat")
    wait("authorized copilot", lambda p, r: p["remote"] and r["seat"] == "Port")
    act(PILOT, look=[1.65, -0.15], shot="copilot")
    act(PILOT, look=[0, 0])
    yaw = state[PILOT]["yaw"]
    act(RIDER, shot="steering")
    wait(
        "helm still live",
        lambda p, r: p["remote"] and not r["missing"] and r["pending"] == 0,
    )
    act(RIDER, "Right", 10)
    wait(
        "remote turn", lambda p, r: abs(math.remainder(p["yaw"] - yaw, math.tau)) > 0.02
    )
    print("Captain confirmed the copilot turn", flush=True)
    if stage == "bridge":
        return
    act(RIDER, "L", 3)
    wait("descent", lambda p, r: p["course"] == 2)
    wait("passenger descent", lambda p, r: p["course"] == r["course"] == 2)
    act(ROLES, shot="descent")
    wait("touchdown", lambda p, r: p["landed"] and r["landed"] and p["course"] == 0)
    wait(
        "level on same apron",
        lambda p, r: (
            max(abs(s["altitude"]) for s in (p, r)) < 0.01
            and abs(p["yaw"] - r["yaw"]) < 0.001
        ),
    )
    act(ROLES, shot="touchdown")
    if stage == "land":
        return
    act(ROLES, "E", 16)
    wait(
        "standing",
        lambda p, r: not p["busy"] and p["local"] and not r["seat"] and not p["remote"],
    )
    act(RIDER, "D", 8, look=[0, 0])
    act(PILOT, look=[math.pi, -0.08], shot="bridge-exit")
    act(PILOT, "W", 17)
    act(RIDER, "W", 13, look=[math.pi, -0.08])
    check(
        all(ready_on_pad(s, False, 4.7) for s in state.values()),
        "Missed inner lift on return",
    )

    for lift, target in (
        ("inner", [[0, -2.67, -12.49], [0, -2.67, -11.51]]),
        ("outer", [[10.62, -10.23, -12.41], [10.62, -10.23, -11.59]]),
    ):
        if lift == "outer":
            act(ROLES, look=[-math.pi / 2, -0.08], shot="passage")
            act(ROLES, "W", 35)
            check(
                all(ready_on_pad(s, True, -2.67) for s in state.values()),
                "Missed outer lift",
            )
        # One call per car. The other client must travel without pressing E.
        caller = PILOT if lift == "inner" else RIDER
        act(caller, "E", 8)
        wait(
            lift + " shared ride",
            lambda p, r: all(
                s["ride"]
                and s["rig"] is not None
                and abs(s["local"][1] - s["rig"][1]) < 0.03
                and math.dist(s["local"], s["rig"]) > 0.71
                for s in (p, r)
            ),
            45,
        )
        act(
            caller, look=[math.pi if lift == "inner" else 0, -0.42], shot=lift + "-lift"
        )
        expected = [0, 1, 0] if lift == "inner" else [0, 0, 0]
        wait(
            lift + " arrival",
            lambda p, r, expected=expected, target=target: all(
                not s["busy"]
                and near(s, pos)
                and math.dist(s["actuators"], expected) < 0.03
                for s, pos in zip((p, r), target)
            ),
        )
        act(ROLES, look=[-math.pi / 2, -0.1])

    # Clear both stanchions, then split so the suits are visible in each view.
    act(ROLES, "W", 17)
    act(PILOT, "W", 7, look=[0, 0])
    act(RIDER, "W", 7, look=[math.pi, 0])
    wait(
        "both on the Moon",
        lambda p, r: (
            p["lock"]
            and p["outside"]
            and r["outside"]
            and p["rig"] is not None
            and r["rig"] is not None
            and near(r, p["rig"], 0.65)
            and near(p, r["rig"], 0.65)
        ),
    )
    check(
        math.dist(state[PILOT]["local"], state[RIDER]["local"]) > 4,
        "Crew did not separate",
    )
    wait(
        "hatch closed",
        lambda p, r: all(
            s["peer_outside"] and not s["missing"] and max(s["actuators"]) < 0.01
            for s in (p, r)
        ),
    )
    act(PILOT, look=[math.pi, -0.12], shot="rider-on-moon")
    act(RIDER, look=[0, -0.12], shot="pilot-on-moon")
    act(ROLES, "R", 13)
    act(ROLES, frames=5, shot="samples")
    wait(
        "surface link restored",
        lambda p, r: (
            all(
                s["peer_outside"]
                and not s["missing"]
                and s["rig"] is not None
                and not s["pending"]
                for s in (p, r)
            )
            and near(p, r["rig"], 0.04)
            and near(r, p["rig"], 0.04)
        ),
    )
    check(
        all(
            s["landed"] and s["outside"] and s["samples"] & MOON for s in state.values()
        )
        and state[RIDER]["aboard"]
        and state[PILOT]["lock"],
        "Missing sample or unsafe ship state",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--game", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument(
        "--stage",
        choices=("bridge", "land", "full"),
        default="full",
        help="Stop after delegated steering, touchdown or surface sampling",
    )
    parser.add_argument(
        "--no-shots",
        action="store_true",
        help="Run the UDP checks without rendering captures",
    )
    parser.add_argument(
        "--impaired",
        action="store_true",
        help="Simulate 55–95 ms per direction with 5%% loss on loopback, implies --no-shots",
    )
    args = parser.parse_args()
    with Pair(args.game, args.out, not args.no_shots, args.impaired) as pair:
        sortie(pair, args.stage)
    print(f"PASS {args.stage}: {len(pair.shots)} screenshots in {pair.out}", flush=True)


if __name__ == "__main__":
    main()
