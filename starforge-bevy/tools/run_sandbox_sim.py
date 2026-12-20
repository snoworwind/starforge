#!/usr/bin/env python3
"""Component 1 Runner: Comprehensive Sandbox Gameplay Simulation (`--sandbox-sim`).

Runs the live Bevy sandbox simulation harness across one or more seed/biome/difficulty/
hardware-fallback matrices, captures screenshots, per-frame telemetry, invariant logs,
and produces automated screenshot anomaly checks + contact sheets + Markdown/JSON reports.

Examples:
    python3 tools/run_sandbox_sim.py --matrix quick
    python3 tools/run_sandbox_sim.py --matrix standard --release
    python3 tools/run_sandbox_sim.py --matrix full --out target/sandbox-full
    python3 tools/run_sandbox_sim.py --seeds 4242,1337 --biomes lush,frozen,volcanic
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

from playtest_lib import (
    project_root,
    run_playtest_invocation,
    write_consolidated_reports,
)

PRESET_MATRICES: dict[str, list[dict]] = {
    "quick": [
        {"id": "lush_normal", "seed": 4242, "biome": "lush", "difficulty": "normal", "extra": []},
    ],
    "standard": [
        {"id": "lush_normal", "seed": 4242, "biome": "lush", "difficulty": "normal", "extra": []},
        {"id": "frozen_hard", "seed": 1337, "biome": "frozen", "difficulty": "hard", "extra": []},
        {
            "id": "volcanic_lowdev",
            "seed": 7777,
            "biome": "volcanic",
            "difficulty": "normal",
            "extra": ["--simulate-low-device"],
        },
    ],
    "full": [
        {"id": "lush_normal", "seed": 4242, "biome": "lush", "difficulty": "normal", "extra": []},
        {"id": "frozen_hard", "seed": 1337, "biome": "frozen", "difficulty": "hard", "extra": []},
        {"id": "volcanic_normal", "seed": 7777, "biome": "volcanic", "difficulty": "normal", "extra": []},
        {"id": "toxic_easy", "seed": 2026, "biome": "toxic", "difficulty": "easy", "extra": []},
        {"id": "ocean_creative", "seed": 8080, "biome": "ocean", "difficulty": "creative", "extra": []},
        {
            "id": "low_device_legacy_lod",
            "seed": 4242,
            "biome": "lush",
            "difficulty": "normal",
            "extra": ["--simulate-low-device", "--legacy-lod", "--clouds-off"],
        },
    ],
}


def parse_args() -> argparse.Namespace:
    ap = argparse.ArgumentParser(description="Run STARFORGE comprehensive sandbox gameplay simulation")
    ap.add_argument("--matrix", choices=sorted(PRESET_MATRICES.keys()), default="quick")
    ap.add_argument("--seeds", help="Comma-separated custom seeds (overrides --matrix)")
    ap.add_argument("--biomes", default="lush", help="Comma-separated biomes for custom runs")
    ap.add_argument("--difficulties", default="normal", help="Comma-separated difficulties for custom runs")
    ap.add_argument("--low-device", action="store_true", help="Pass --simulate-low-device")
    ap.add_argument("--clouds-off", action="store_true", help="Pass --clouds-off")
    ap.add_argument("--legacy-lod", action="store_true", help="Pass --legacy-lod")
    ap.add_argument("--no-capture", action="store_true", help="Disable PNG screenshots for faster CI")
    ap.add_argument("--max-frames", type=int, default=1800)
    ap.add_argument("--timeout", type=int, default=600, help="Per-run timeout in seconds")
    ap.add_argument("--release", action="store_true", help="Build/run with --release")
    ap.add_argument("--bin", dest="binary", help="Path to prebuilt starforge-bevy binary")
    ap.add_argument("--out", default="target/playtest-sandbox", help="Output root directory")
    return ap.parse_args()


def main() -> int:
    args = parse_args()
    repo_dir = project_root()
    out_root = (repo_dir / args.out).resolve()

    if args.seeds:
        scenarios = []
        extra = []
        if args.low_device:
            extra.append("--simulate-low-device")
        if args.clouds_off:
            extra.append("--clouds-off")
        if args.legacy_lod:
            extra.append("--legacy-lod")
        for seed_s in args.seeds.split(","):
            seed = int(seed_s.strip())
            for biome in [b.strip() for b in args.biomes.split(",") if b.strip()]:
                for diff in [d.strip() for d in args.difficulties.split(",") if d.strip()]:
                    scenarios.append(
                        {
                            "id": f"s{seed}_{biome}_{diff}",
                            "seed": seed,
                            "biome": biome,
                            "difficulty": diff,
                            "extra": list(extra),
                        }
                    )
    else:
        scenarios = PRESET_MATRICES[args.matrix]

    results = []
    for sc in scenarios:
        print(
            f"[sandbox-sim] Running {sc['id']} (seed={sc['seed']} biome={sc['biome']} diff={sc['difficulty']})..."
        )
        res = run_playtest_invocation(
            repo_dir=repo_dir,
            run_id=sc["id"],
            mode_flag="--sandbox-sim",
            mode_name="sandbox",
            out_dir=out_root / sc["id"],
            seed=sc["seed"],
            biome=sc["biome"],
            difficulty=sc["difficulty"],
            no_capture=args.no_capture,
            max_frames=args.max_frames,
            extra_flags=sc["extra"],
            binary=args.binary,
            release=args.release,
            timeout_sec=args.timeout,
        )
        results.append(res)
        print(
            f"[sandbox-sim] {sc['id']}: {'PASS' if res.passed else 'FAIL'} "
            f"(exit={res.exit_code}, wall={res.wall_seconds:.1f}s, shots={len(res.screenshots)})"
        )

    md_path, json_path = write_consolidated_reports(
        out_root, "STARFORGE Comprehensive Sandbox Simulation Report", results
    )
    print(f"[sandbox-sim] Report written to:\n  - {md_path}\n  - {json_path}")
    return 0 if all(r.passed for r in results) else 1


if __name__ == "__main__":
    sys.exit(main())
