#!/usr/bin/env python3
"""Component 2 Runner: Full Playthrough Completion Test (`--playthrough-test`) +
Static Progression / Soft-Lock Auditor.

Verifies the entire 34-step dual-chapter completion flow, 6 real-world playthrough
pitfalls (mid-Chapter-1 save/load, premature flag resets, post-warp space save guard,
night geothermal/battery recovery, space combat death/respawn, real Colony Core cycle),
Frontier Guild end-to-end delivery/survey, and static data reachability.

Examples:
    python3 tools/run_playthrough_test.py --audit-only
    python3 tools/run_playthrough_test.py --seeds 4242 --difficulties normal
    python3 tools/run_playthrough_test.py --seeds 4242,1337 --difficulties normal,hard --release
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

from playtest_lib import (
    project_root,
    run_playtest_invocation,
    write_consolidated_reports,
)


def static_progression_audit(repo_dir: Path) -> tuple[bool, list[str]]:
    """Fast static check of src/data.rs & src/frontier.rs (runs in <1s without GPU)."""
    data_src = (repo_dir / "src/data.rs").read_text(encoding="utf-8")
    frontier_src = (repo_dir / "src/frontier.rs").read_text(encoding="utf-8")
    notes: list[str] = []
    ok = True

    # Extract QUESTS slice
    q_start = data_src.find("pub const QUESTS:")
    q_end = data_src.find("];", q_start)
    q_block = data_src[q_start:q_end]
    quest_ids = re.findall(r'id:\s*"([^"]+)"', q_block)
    notes.append(f"- Static Audit: Found **{len(quest_ids)}** main quests (`{quest_ids[0]}` -> `{quest_ids[-1]}`).")
    if len(quest_ids) < 34:
        ok = False
        notes.append(f"- **[FAIL]** Expected at least 34 main quests, found {len(quest_ids)}")
    if len(set(quest_ids)) != len(quest_ids):
        ok = False
        notes.append("- **[FAIL]** Duplicate quest IDs detected in `QUESTS`")

    # Extract TECHS slice and check DAG acyclicity
    t_start = data_src.find("pub const TECHS:")
    t_end = data_src.find("];", t_start)
    t_block = data_src[t_start:t_end]
    tech_entries = re.findall(r'id:\s*"([^"]+)"[\s\S]*?req:\s*&\[([^\]]*)\]', t_block)
    tech_map: dict[str, list[str]] = {}
    for tid, req_raw in tech_entries:
        reqs = re.findall(r'"([^"]+)"', req_raw)
        tech_map[tid] = reqs

    missing_reqs = [
        f"{t}->{r}" for t, reqs in tech_map.items() for r in reqs if r not in tech_map
    ]
    cycles: list[str] = []
    for tid in tech_map:
        stack = list(tech_map[tid])
        seen = set()
        while stack:
            cur = stack.pop()
            if cur == tid:
                cycles.append(tid)
                break
            if cur not in seen:
                seen.add(cur)
                stack.extend(tech_map.get(cur, []))

    if missing_reqs or cycles:
        ok = False
        notes.append(f"- **[FAIL]** Tech DAG broken: missing={missing_reqs}, cycles={cycles}")
    else:
        notes.append(f"- Static Audit: All **{len(tech_map)}** technologies form a valid acyclic DAG.")

    # Verify every quest tech requirement exists in TECHS
    quest_techs = re.findall(r'tech:\s*Some\("([^"]+)"\)', q_block)
    bad_qt = [t for t in quest_techs if t not in tech_map]
    if bad_qt:
        ok = False
        notes.append(f"- **[FAIL]** Quests reference unknown techs: {bad_qt}")

    # Verify Frontier contracts count & tech references
    c_start = frontier_src.find("pub const CONTRACTS:")
    c_end = frontier_src.find("];", c_start)
    c_block = frontier_src[c_start:c_end]
    contracts = re.findall(r'order!\(\s*"([^"]+)"', c_block)
    notes.append(f"- Static Audit: Verified **{len(contracts)}** Frontier Guild contracts.")
    if len(contracts) < 20:
        ok = False
        notes.append(f"- **[FAIL]** Unexpectedly low Frontier contracts count: {len(contracts)}")

    return ok, notes


def parse_args() -> argparse.Namespace:
    ap = argparse.ArgumentParser(description="Run STARFORGE full 34-step playthrough completion test")
    ap.add_argument("--audit-only", action="store_true", help="Run only the fast static soft-lock audit")
    ap.add_argument("--seeds", default="4242", help="Comma-separated world seeds")
    ap.add_argument("--biomes", default="lush", help="Comma-separated starting biomes")
    ap.add_argument("--difficulties", default="normal", help="Comma-separated difficulties (easy,normal,hard)")
    ap.add_argument("--no-capture", action="store_true", help="Disable PNG screenshots for faster CI")
    ap.add_argument("--max-frames", type=int, default=2400)
    ap.add_argument("--timeout", type=int, default=600)
    ap.add_argument("--release", action="store_true")
    ap.add_argument("--bin", dest="binary", help="Path to prebuilt starforge-bevy binary")
    ap.add_argument("--out", default="target/playtest-playthrough")
    return ap.parse_args()


def main() -> int:
    args = parse_args()
    repo_dir = project_root()
    out_root = (repo_dir / args.out).resolve()
    out_root.mkdir(parents=True, exist_ok=True)

    audit_ok, audit_notes = static_progression_audit(repo_dir)
    for note in audit_notes:
        print(note)

    if args.audit_only:
        (out_root / "static_audit.json").write_text(
            json.dumps({"pass": audit_ok, "notes": audit_notes}, indent=2, ensure_ascii=False),
            encoding="utf-8",
        )
        return 0 if audit_ok else 1

    results = []
    for seed_s in args.seeds.split(","):
        seed = int(seed_s.strip())
        for biome in [b.strip() for b in args.biomes.split(",") if b.strip()]:
            for diff in [d.strip() for d in args.difficulties.split(",") if d.strip()]:
                run_id = f"playthrough_s{seed}_{biome}_{diff}"
                print(f"[playthrough] Running {run_id}...")
                res = run_playtest_invocation(
                    repo_dir=repo_dir,
                    run_id=run_id,
                    mode_flag="--playthrough-test",
                    mode_name="playthrough",
                    out_dir=out_root / run_id,
                    seed=seed,
                    biome=biome,
                    difficulty=diff,
                    no_capture=args.no_capture,
                    max_frames=args.max_frames,
                    extra_flags=[],
                    binary=args.binary,
                    release=args.release,
                    timeout_sec=args.timeout,
                )
                results.append(res)
                print(
                    f"[playthrough] {run_id}: {'PASS' if res.passed else 'FAIL'} "
                    f"(exit={res.exit_code}, wall={res.wall_seconds:.1f}s, shots={len(res.screenshots)})"
                )

    md_path, json_path = write_consolidated_reports(
        out_root,
        "STARFORGE Full Playthrough Completion & Pitfall Report",
        results,
        extra_notes=["## Static Progression Audit", "", *audit_notes],
    )
    print(f"[playthrough] Report written to:\n  - {md_path}\n  - {json_path}")
    return 0 if (audit_ok and all(r.passed for r in results)) else 1


if __name__ == "__main__":
    sys.exit(main())
