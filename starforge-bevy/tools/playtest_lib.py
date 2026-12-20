#!/usr/bin/env python3
"""Shared orchestration, screenshot analysis, telemetry inspection, and reporting
utilities for STARFORGE Bevy playtest harnesses (`--sandbox-sim` & `--playthrough-test`).
"""

from __future__ import annotations

import json
import math
import os
import re
import shutil
import subprocess
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

try:
    from PIL import Image, ImageDraw, ImageStat
    HAS_PIL = True
except ImportError:
    HAS_PIL = False


PANIC_RE = re.compile(r"(panicked at|^panic:|thread '.*' panicked|SIGSEGV|SIGABRT)", re.I)
ECS_WARN_RE = re.compile(r"(Encountered an error in command|Widget rect .* changed id between passes)")
ERROR_RE = re.compile(r"\b(ERROR|CRITICAL|ANOMALY_CRIT)\b")


@dataclass
class ScreenshotAnalysis:
    seq: int
    name: str
    phase: str
    frame: int
    mode: str
    rel_path: str
    exists: bool
    bytes_size: int = 0
    width: int = 0
    height: int = 0
    mean_luma: float = 0.0
    std_luma: float = 0.0
    black_ratio: float = 0.0
    clipped_ratio: float = 0.0
    magenta_ratio: float = 0.0
    border_black_ratio: float = 0.0
    flags: list[str] = field(default_factory=list)


@dataclass
class RunResult:
    run_id: str
    mode: str
    seed: int
    biome: str
    difficulty: str
    extra_flags: list[str]
    out_dir: Path
    exit_code: int
    timed_out: bool
    wall_seconds: float
    panics: list[str]
    error_lines: list[str]
    ecs_warnings: list[str]
    summary: dict[str, Any] | None
    checks: list[dict[str, Any]]
    telemetry_count: int
    telemetry_stats: dict[str, Any]
    screenshots: list[ScreenshotAnalysis]
    contact_sheet: Path | None
    passed: bool


def project_root() -> Path:
    return Path(__file__).resolve().parent.parent


def build_command(
    repo_dir: Path,
    game_args: list[str],
    binary: str | None = None,
    release: bool = False,
) -> list[str]:
    if binary:
        cmd = [binary, *game_args]
    else:
        cmd = ["cargo", "run", "--locked"]
        if release:
            cmd.append("--release")
        cmd.extend(["--", *game_args])

    # On headless Linux without DISPLAY/WAYLAND_DISPLAY, wrap automatically with xvfb-run.
    if (
        sys.platform.startswith("linux")
        and not os.environ.get("DISPLAY")
        and not os.environ.get("WAYLAND_DISPLAY")
        and shutil.which("xvfb-run")
    ):
        cmd = ["xvfb-run", "-a", "-s", "-screen 0 1920x1080x24", *cmd]
    return cmd


def analyze_screenshots(
    out_dir: Path,
    shot_entries: list[dict[str, Any]],
    expected_res: tuple[int, int] | None = None,
) -> tuple[list[ScreenshotAnalysis], Path | None]:
    analyses: list[ScreenshotAnalysis] = []
    prev_thumb = None

    for entry in shot_entries:
        rel = entry.get("file", "")
        abs_path = out_dir / rel
        mode = entry.get("mode", "Unknown")
        sa = ScreenshotAnalysis(
            seq=int(entry.get("seq", 0)),
            name=str(entry.get("name", "")),
            phase=str(entry.get("phase", "")),
            frame=int(entry.get("frame", 0)),
            mode=mode,
            rel_path=rel,
            exists=abs_path.is_file(),
        )
        if not sa.exists:
            sa.flags.append("MISSING_FILE")
            analyses.append(sa)
            continue

        sa.bytes_size = abs_path.stat().st_size
        if sa.bytes_size < 1024:
            sa.flags.append("TINY_OR_CORRUPT_PNG")

        if HAS_PIL:
            try:
                with Image.open(abs_path) as im:
                    rgb = im.convert("RGB")
                    sa.width, sa.height = rgb.size
                    gray = rgb.convert("L")
                    stat = ImageStat.Stat(gray)
                    sa.mean_luma = float(stat.mean[0])
                    sa.std_luma = float(stat.stddev[0])

                    hist = gray.histogram()
                    total_px = max(1, sa.width * sa.height)
                    sa.black_ratio = sum(hist[:5]) / total_px
                    sa.clipped_ratio = sum(hist[251:]) / total_px

                    # Space/Warping modes naturally have dark backgrounds, so only flag
                    # near-zero black frames on non-space scenes or truly 100% black frames.
                    if sa.mean_luma < 0.8:
                        sa.flags.append("PURE_BLACK_FRAME")
                    elif sa.mean_luma < 4.0 and mode not in ("Space", "Warping", "Station"):
                        sa.flags.append("NEAR_BLACK_FRAME")

                    if sa.std_luma < 1.5:
                        sa.flags.append("FLAT_SINGLE_COLOR")
                    if sa.clipped_ratio > 0.85:
                        sa.flags.append("OVEREXPOSED_CLIPPED")
                    if expected_res is not None and (sa.width, sa.height) != expected_res:
                        sa.flags.append(
                            f"RES_MISMATCH:{sa.width}x{sa.height}!=expected_{expected_res[0]}x{expected_res[1]}"
                        )
                    # Sample down for fast magenta (missing texture/shader) and letterbox border checks
                    sample_rgb = rgb.resize((160, 90))
                    px = list(sample_rgb.getdata())
                    magenta_cnt = sum(1 for (r, g, b) in px if r > 210 and g < 45 and b > 210)
                    sa.magenta_ratio = magenta_cnt / max(1, len(px))
                    if sa.magenta_ratio > 0.01:
                        sa.flags.append(f"MAGENTA_MISSING_TEX:{sa.magenta_ratio:.2%}")
                    # Border black-bar / viewport clipping detector (top/bottom 4 rows & left/right 4 cols)
                    bw, bh = sample_rgb.size
                    border_px = []
                    for y in range(bh):
                        for x in range(bw):
                            if y < 3 or y >= bh - 3 or x < 3 or x >= bw - 3:
                                r, g, b = px[y * bw + x]
                                border_px.append(r < 4 and g < 4 and b < 4)
                    sa.border_black_ratio = sum(border_px) / max(1, len(border_px))
                    if sa.border_black_ratio > 0.92 and mode not in ("Space", "Warping", "Station"):
                        sa.flags.append("BLACK_BORDER_LETTERBOX")
                    # Underground sealed-cave lighting QA checks
                    if sa.name == "cave_day_unlit" and sa.mean_luma > 45.0:
                        sa.flags.append(f"CAVE_DAYLIGHT_LEAK(luma={sa.mean_luma:.0f})")
                    if sa.name in ("cave_day_lit", "cave_night_lit") and sa.mean_luma < 8.0:
                        sa.flags.append(f"CAVE_LAMP_TOO_DARK(luma={sa.mean_luma:.0f})")

                    thumb = gray.resize((64, 36))
                    if prev_thumb is not None:
                        diff = sum(
                            abs(a - b)
                            for a, b in zip(thumb.getdata(), prev_thumb.getdata())
                        ) / (64 * 36)
                        if diff < 0.25:
                            sa.flags.append("FROZEN_DUPLICATE_FRAME")
                    prev_thumb = thumb
            except Exception as exc:
                sa.flags.append(f"PNG_DECODE_ERR:{exc}")
        analyses.append(sa)

    contact_sheet = None
    if HAS_PIL:
        valid = [a for a in analyses if a.exists and a.width > 0]
        if valid:
            contact_sheet = build_contact_sheet(out_dir, valid)

    return analyses, contact_sheet


def build_contact_sheet(
    out_dir: Path, items: list[ScreenshotAnalysis]
) -> Path | None:
    cols = 3
    rows = math.ceil(len(items) / cols)
    tw, th = 420, 236
    pad = 14
    header_h = 26
    canvas_w = cols * tw + (cols + 1) * pad
    canvas_h = rows * (th + header_h) + (rows + 1) * pad
    sheet = Image.new("RGB", (canvas_w, canvas_h), (14, 20, 28))
    draw = ImageDraw.Draw(sheet)

    for idx, item in enumerate(items):
        r, c = divmod(idx, cols)
        x0 = pad + c * (tw + pad)
        y0 = pad + r * (th + header_h + pad)
        try:
            with Image.open(out_dir / item.rel_path) as im:
                im = im.convert("RGB").resize((tw, th), Image.Resampling.LANCZOS)
                sheet.paste(im, (x0, y0 + header_h))
        except Exception:
            continue
        status_color = (240, 96, 96) if item.flags else (102, 238, 216)
        tag = f"#{item.seq:02d} {item.name} [f={item.frame} {item.mode}]"
        if item.flags:
            tag += " !" + ",".join(item.flags[:2])
        draw.rectangle([x0, y0, x0 + tw, y0 + header_h], fill=(22, 34, 48))
        draw.text((x0 + 6, y0 + 6), tag[:64], fill=status_color)

    out_path = out_dir / "contact_sheet.png"
    sheet.save(out_path)
    return out_path



def analyze_telemetry(telem_path: Path) -> tuple[int, dict[str, Any]]:
    if not telem_path.is_file():
        return 0, {}
    rows: list[dict[str, Any]] = []
    for ln in telem_path.read_text("utf-8").splitlines():
        ln = ln.strip()
        if not ln:
            continue
        try:
            rows.append(json.loads(ln))
        except Exception:
            continue
    if not rows:
        return 0, {}
    ent_counts = [int(r.get("entity_count", 0)) for r in rows if "entity_count" in r]
    phase_dt: dict[str, list[float]] = {}
    teleport_spikes = 0
    prev_planet_pos = None
    for r in rows:
        ph = str(r.get("phase", "unknown"))
        phase_dt.setdefault(ph, []).append(float(r.get("dt_ms", 0.0)))
        if r.get("mode") == "Planet":
            pos = r.get("player_pos")
            if isinstance(pos, list) and len(pos) == 3:
                if prev_planet_pos is not None:
                    d = math.dist(pos, prev_planet_pos)
                    if d > 45.0:
                        teleport_spikes += 1
                prev_planet_pos = pos
        else:
            prev_planet_pos = None
    slowest_phases = sorted(
        ((ph, sum(v) / len(v), max(v), len(v)) for ph, v in phase_dt.items() if v),
        key=lambda x: x[1],
        reverse=True,
    )[:5]
    return len(rows), {
        "samples": len(rows),
        "entity_min": min(ent_counts) if ent_counts else 0,
        "entity_max": max(ent_counts) if ent_counts else 0,
        "planet_teleport_spikes": teleport_spikes,
        "slowest_phases": [
            {"phase": p, "mean_ms": round(m, 1), "max_ms": round(mx, 1), "samples": n}
            for p, m, mx, n in slowest_phases
        ],
    }

def run_playtest_invocation(
    *,
    repo_dir: Path,
    run_id: str,
    mode_flag: str,
    mode_name: str,
    out_dir: Path,
    seed: int,
    biome: str,
    difficulty: str,
    no_capture: bool,
    max_frames: int | None,
    extra_flags: list[str],
    binary: str | None,
    release: bool,
    timeout_sec: int,
) -> RunResult:
    out_dir.mkdir(parents=True, exist_ok=True)
    saves_dir = out_dir / "saves"
    saves_dir.mkdir(parents=True, exist_ok=True)

    game_args = [
        mode_flag,
        str(out_dir),
        "--sim-seed",
        str(seed),
        "--sim-biome",
        biome,
        "--sim-difficulty",
        difficulty,
    ]
    if no_capture:
        game_args.append("--sim-no-capture")
    if max_frames is not None:
        game_args.extend(["--sim-max-frames", str(max_frames)])
    game_args.extend(extra_flags)

    cmd = build_command(repo_dir, game_args, binary=binary, release=release)
    env = os.environ.copy()
    env["STARFORGE_SAVES_DIR"] = str(saves_dir)
    env["STARFORGE_ASSET_DIR"] = str(repo_dir / "assets")
    env["BEVY_ASSET_ROOT"] = str(repo_dir)
    env["CARGO_MANIFEST_DIR"] = str(repo_dir)
    env["RUST_BACKTRACE"] = "1"
    if (
        sys.platform.startswith("linux")
        and not os.environ.get("DISPLAY")
        and not os.environ.get("WAYLAND_DISPLAY")
        and not env.get("VK_ICD_FILENAMES")
    ):
        lvp = Path("/usr/share/vulkan/icd.d/lvp_icd.x86_64.json")
        if lvp.is_file():
            env["VK_ICD_FILENAMES"] = str(lvp)
            env.setdefault("WGPU_POWER_PREF", "low")
            # Under headless Mesa Lavapipe software rendering, disable heavy clouds/TAA
            # and enable fast compact stepping so tests never segfault or time out.
            for fl in ("--clouds-off", "--simulate-low-device", "--sim-fast"):
                if fl not in cmd:
                    cmd.append(fl)

    log_path = out_dir / "process.log"
    t0 = time.monotonic()
    timed_out = False
    exit_code = -1
    output_text = ""

    try:
        proc = subprocess.run(
            cmd,
            cwd=str(repo_dir),
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=timeout_sec,
        )
        exit_code = proc.returncode
        output_text = proc.stdout or ""
    except subprocess.TimeoutExpired as exc:
        timed_out = True
        exit_code = 124
        out = exc.stdout
        if isinstance(out, bytes):
            output_text = out.decode("utf-8", errors="replace")
        else:
            output_text = out or ""
        output_text += f"\n[RUNNER] TIMEOUT after {timeout_sec}s\n"
    wall = time.monotonic() - t0
    log_path.write_text(output_text, encoding="utf-8")

    panics = [ln.strip() for ln in output_text.splitlines() if PANIC_RE.search(ln)]
    error_lines = [ln.strip() for ln in output_text.splitlines() if ERROR_RE.search(ln)]
    ecs_warnings = [ln.strip() for ln in output_text.splitlines() if ECS_WARN_RE.search(ln)]

    summary_path = out_dir / "summary.json"
    summary = json.loads(summary_path.read_text("utf-8")) if summary_path.is_file() else None
    checks_path = out_dir / "checks.json"
    checks = json.loads(checks_path.read_text("utf-8")) if checks_path.is_file() else []
    telem_path = out_dir / "telemetry.jsonl"
    telem_count, telem_stats = analyze_telemetry(telem_path)

    shot_entries = (summary or {}).get("screenshots", [])
    screenshots, contact_sheet = analyze_screenshots(out_dir, shot_entries)
    bad_shots = [s for s in screenshots if any(f in ("MISSING_FILE", "PURE_BLACK_FRAME", "FLAT_SINGLE_COLOR") for f in s.flags)]

    passed = (
        not timed_out
        and exit_code == 0
        and not panics
        and summary is not None
        and bool(summary.get("overall_pass"))
        and len(bad_shots) == 0
    )

    return RunResult(
        run_id=run_id,
        mode=mode_name,
        seed=seed,
        biome=biome,
        difficulty=difficulty,
        extra_flags=extra_flags,
        out_dir=out_dir,
        exit_code=exit_code,
        timed_out=timed_out,
        wall_seconds=wall,
        panics=panics,
        error_lines=error_lines,
        ecs_warnings=ecs_warnings,
        summary=summary,
        checks=checks,
        telemetry_count=telem_count,
        telemetry_stats=telem_stats,
        screenshots=screenshots,
        contact_sheet=contact_sheet,
        passed=passed,
    )


def write_consolidated_reports(
    root_out: Path, title: str, results: list[RunResult], extra_notes: list[str] | None = None
) -> tuple[Path, Path]:
    root_out.mkdir(parents=True, exist_ok=True)
    json_path = root_out / "diagnostic_report.json"
    md_path = root_out / "diagnostic_report.md"

    payload = {
        "title": title,
        "overall_pass": all(r.passed for r in results) and len(results) > 0,
        "runs": [
            {
                "run_id": r.run_id,
                "mode": r.mode,
                "seed": r.seed,
                "biome": r.biome,
                "difficulty": r.difficulty,
                "extra_flags": r.extra_flags,
                "passed": r.passed,
                "exit_code": r.exit_code,
                "timed_out": r.timed_out,
                "wall_seconds": round(r.wall_seconds, 2),
                "telemetry_frames": r.telemetry_count,
                "telemetry_stats": r.telemetry_stats,
                "panics": r.panics[:10],
                "ecs_warnings": r.ecs_warnings[:10],
                "summary": r.summary,
                "screenshots": [s.__dict__ for s in r.screenshots],
                "contact_sheet": str(r.contact_sheet) if r.contact_sheet else None,
            }
            for r in results
        ],
    }
    json_path.write_text(json.dumps(payload, indent=2, ensure_ascii=False), encoding="utf-8")

    lines = [
        f"# {title}",
        "",
        f"- **Overall Result**: {'PASS' if payload['overall_pass'] else 'FAIL'}",
        f"- **Total Runs**: {len(results)} (Passed: {sum(1 for r in results if r.passed)}, Failed: {sum(1 for r in results if not r.passed)})",
        "",
    ]
    if extra_notes:
        lines.extend(extra_notes)
        lines.append("")

    lines.extend([
        "## Matrix Summary",
        "",
        "| Run | Seed | Biome | Difficulty | Status | Checks (P/F/W) | Crit Anomalies | p95 ms | Shots | Wall s |",
        "|---|---:|---|---|---|---:|---:|---:|---:|---:|",
    ])
    for r in results:
        sm = r.summary or {}
        ft = sm.get("frame_times", {})
        chk = f"{sm.get('checks_passed', 0)}/{sm.get('checks_failed', 0)}/{sm.get('checks_warned', 0)}"
        lines.append(
            f"| `{r.run_id}` | {r.seed} | `{r.biome}` | `{r.difficulty}` | "
            f"{'PASS' if r.passed else 'FAIL'} | {chk} | {sm.get('critical_anomalies', '-')} | "
            f"{ft.get('p95_ms', 0.0):.1f} | {len(r.screenshots)} | {r.wall_seconds:.1f} |"
        )

    for r in results:
        lines.extend(["", f"## Run Detail: `{r.run_id}`", ""])
        if r.panics:
            lines.append("### Panics Detected")
            for p in r.panics[:10]:
                lines.append(f"- `{p}`")
        if r.ecs_warnings:
            lines.append("### Engine / UI Warnings Detected")
            for w in r.ecs_warnings[:10]:
                lines.append(f"- `{w}`")
        failed_checks = [c for c in r.checks if c.get("status") != "pass"]
        if failed_checks:
            lines.append("### Failed / Warned Checks")
            for c in failed_checks:
                lines.append(
                    f"- **[{c['status'].upper()}]** `{c['id']}` (phase `{c['phase']}`, f={c['frame']}): {c['detail']}"
                )
        anomalies = (r.summary or {}).get("anomalies", [])
        if anomalies:
            lines.append("### Runtime Invariant Anomalies")
            for a in anomalies:
                lines.append(
                    f"- **[{a['severity'].upper()}]** `{a['category']}` (phase `{a['phase']}`, f={a['frame']}): {a['message']}"
                )
        flagged_shots = [s for s in r.screenshots if s.flags]
        if flagged_shots:
            lines.append("### Screenshot Anomalies")
            for s in flagged_shots:
                lines.append(
                    f"- `{s.rel_path}` (mode={s.mode}, luma={s.mean_luma:.1f}, std={s.std_luma:.1f}): {', '.join(s.flags)}"
                )
        lines.append(f"- Logs: `{r.out_dir / 'events.log'}`, `{r.out_dir / 'process.log'}`")
        ts = r.telemetry_stats
        if ts:
            lines.append(
                f"- Telemetry: `{r.out_dir / 'telemetry.jsonl'}` ({r.telemetry_count} records, "
                f"entities={ts.get('entity_min', 0)}..{ts.get('entity_max', 0)}, "
                f"planet_teleport_spikes={ts.get('planet_teleport_spikes', 0)})"
            )
            if ts.get("slowest_phases"):
                top = ", ".join(
                    f"`{p['phase']}` ({p['mean_ms']}ms avg)" for p in ts["slowest_phases"][:3]
                )
                lines.append(f"- Slowest Phases: {top}")
        else:
            lines.append(f"- Telemetry: `{r.out_dir / 'telemetry.jsonl'}` ({r.telemetry_count} records)")
        if r.contact_sheet:
            lines.append(f"- Contact Sheet: `{r.contact_sheet}`")

    md_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return md_path, json_path
