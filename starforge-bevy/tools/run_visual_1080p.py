#!/usr/bin/env python3
"""1080p Multi-Scene Visual & Rendering QA Runner for STARFORGE Bevy.

Captures real 1920x1080 screenshots across diverse biomes, camera perspectives,
lighting/weather conditions, dense factory/machine clusters, UI overlays,
atmospheric flight, deep-space orbit, and space station docking.

Runs scenes in small batches (2-4 scenes per process) so even headless software
Vulkan (Mesa Lavapipe) captures crisp 1920x1080 frames cleanly without hitting
per-frame Vulkan descriptor OOM, then merges all results into one unified
visual QA report and high-resolution contact sheet.
"""

from __future__ import annotations

import argparse
import json
import math
import shutil
import sys
import time
from pathlib import Path
from typing import Any

from playtest_lib import (
    HAS_PIL,
    ScreenshotAnalysis,
    analyze_screenshots,
    project_root,
    run_playtest_invocation,
)

if HAS_PIL:
    from PIL import Image, ImageDraw


# Default 12-scene 1080p visual QA suite grouped into memory-safe batches.
DEFAULT_BATCHES: list[dict[str, Any]] = [
    {
        "batch_id": "b1_lush_ground_factory",
        "biome": "lush",
        "seed": 4242,
        "scenes": ["lush_day_1p", "lush_day_3p", "factory_machines"],
    },
    {
        "batch_id": "b2_lighting_weather_ui",
        "biome": "lush",
        "seed": 4242,
        "scenes": ["dusk_sunset", "night_lightning", "ui_tech_tree", "ui_frontier_relay"],
    },
    {
        "batch_id": "b3_flight_space_station",
        "biome": "lush",
        "seed": 4242,
        "scenes": ["atmo_flight", "space_orbit", "station_dock"],
    },
    {
        "batch_id": "b4_frozen_biome",
        "biome": "frozen",
        "seed": 1337,
        "scenes": ["frozen_biome"],
    },
    {
        "batch_id": "b5_volcanic_biome",
        "biome": "volcanic",
        "seed": 7777,
        "scenes": ["volcanic_biome"],
    },
    {
        "batch_id": "b6_underground_caves",
        "biome": "lush",
        "seed": 4242,
        "scenes": ["cave_day_unlit", "cave_day_lit", "cave_night_lit"],
    },
]

SCENE_DESCRIPTIONS: dict[str, str] = {
    "lush_day_1p": "绿意星球白天第一人称视角（地形/植被/HUD/天空/水体）",
    "lush_day_3p": "绿意星球白天第三人称视角（角色模型/背包/阴影/相机距离）",
    "factory_machines": "14台工业机器集群俯视视角（太阳能/电缆/电池/矿机/传送带/熔炉/箱子/水泵/管道/储罐/炮塔/殖民核心）",
    "dusk_sunset": "黄昏日落低角度光照（暖色调/长阴影/地平线过渡）",
    "night_lightning": "夜晚雷暴天气（暗光曝光/机器自发光/闪电特效/可读性）",
    "ui_tech_tree": "科技树 UI 面板（1080p 布局/字体清晰度/节点连线/无裁切）",
    "ui_frontier_relay": "开拓者公会星光中继 UI 面板（多标签页/文字排布/边界检查）",
    "atmo_flight": "大气层内飞行视角（飞船模型/推进尾焰/高空地表LOD/飞行HUD）",
    "space_orbit": "深空轨道视角（行星球体/星空背景/轨道HUD/无地表Chunk残留）",
    "station_dock": "空间站停靠视角（空间站几何/停靠引导HUD/光照对比度）",
    "frozen_biome": "冰封星球白天视角（冰雪高光防过曝/冷色调雾效/植被）",
    "volcanic_biome": "熔岩星球白天视角（暗色玄武岩/岩浆对比度/热雾氛围）",
    "desert_biome": "沙漠星球白天视角（沙丘材质/强日光曝光/视野清晰度）",
    "cave_day_unlit": "白天全封闭无灯地下洞穴（检测日光穿墙漏光/全局环境光无遮蔽/曝光反噬）",
    "cave_day_lit": "白天全封闭地下洞穴+人工光源（检测灯块照明/晶体灯/荧光蕈对比度）",
    "cave_night_lit": "夜晚全封闭地下洞穴+同组光源（与白天洞穴对比验证昼夜漏光漂移）",
}


def build_hi_res_contact_sheet(
    out_dir: Path, items: list[ScreenshotAnalysis]
) -> Path | None:
    if not HAS_PIL or not items:
        return None
    cols = 3
    rows = math.ceil(len(items) / cols)
    tw, th = 640, 360
    pad = 16
    header_h = 30
    canvas_w = cols * tw + (cols + 1) * pad
    canvas_h = rows * (th + header_h) + (rows + 1) * pad
    sheet = Image.new("RGB", (canvas_w, canvas_h), (12, 16, 22))
    draw = ImageDraw.Draw(sheet)

    for idx, item in enumerate(items):
        r, c = divmod(idx, cols)
        x0 = pad + c * (tw + pad)
        y0 = pad + r * (th + header_h + pad)
        img_path = out_dir / item.rel_path
        if img_path.is_file():
            with Image.open(img_path) as im:
                im = im.convert("RGB").resize((tw, th), Image.Resampling.LANCZOS)
                sheet.paste(im, (x0, y0 + header_h))
        status_color = (255, 110, 110) if item.flags else (110, 240, 210)
        tag = f"#{item.seq:02d} {item.name} ({item.width}x{item.height} | luma={item.mean_luma:.0f} | {item.mode})"
        if item.flags:
            tag += " !" + ",".join(item.flags[:2])
        draw.rectangle([x0, y0, x0 + tw, y0 + header_h], fill=(20, 30, 44))
        draw.text((x0 + 8, y0 + 8), tag[:92], fill=status_color)

    out_path = out_dir / "visual_1080p_contact_sheet.png"
    sheet.save(out_path)
    return out_path


def write_visual_report(
    out_dir: Path,
    target_res: tuple[int, int],
    batch_summaries: list[dict[str, Any]],
    shots: list[ScreenshotAnalysis],
    contact_sheet: Path | None,
    total_wall: float,
) -> tuple[Path, Path]:
    flagged = [s for s in shots if s.flags]
    all_batches_ok = all(b["passed"] for b in batch_summaries)
    exact_res_count = sum(
        1 for s in shots if s.exists and (s.width, s.height) == target_res
    )

    payload = {
        "suite": "visual_1080p",
        "target_resolution": f"{target_res[0]}x{target_res[1]}",
        "total_wall_seconds": round(total_wall, 2),
        "batches_passed": sum(1 for b in batch_summaries if b["passed"]),
        "batches_total": len(batch_summaries),
        "screenshots_total": len(shots),
        "screenshots_exact_res": exact_res_count,
        "screenshots_flagged": len(flagged),
        "overall_pass": all_batches_ok and len(shots) > 0 and exact_res_count == len(shots),
        "contact_sheet": str(contact_sheet.name) if contact_sheet else None,
        "batches": batch_summaries,
        "screenshots": [
            {
                "seq": s.seq,
                "name": s.name,
                "description": SCENE_DESCRIPTIONS.get(s.name, s.name),
                "mode": s.mode,
                "file": s.rel_path,
                "width": s.width,
                "height": s.height,
                "bytes_size": s.bytes_size,
                "mean_luma": round(s.mean_luma, 2),
                "std_luma": round(s.std_luma, 2),
                "black_ratio": round(s.black_ratio, 4),
                "clipped_ratio": round(s.clipped_ratio, 4),
                "magenta_ratio": round(s.magenta_ratio, 4),
                "border_black_ratio": round(s.border_black_ratio, 4),
                "flags": s.flags,
            }
            for s in shots
        ],
    }

    json_path = out_dir / "visual_1080p_report.json"
    json_path.write_text(json.dumps(payload, indent=2, ensure_ascii=False), "utf-8")

    lines = [
        f"# STARFORGE 1080p Multi-Scene Visual QA Report",
        "",
        f"- **Target Resolution**: `{target_res[0]}x{target_res[1]}`",
        f"- **Overall Verdict**: `{'PASS' if payload['overall_pass'] else 'FAIL'}`",
        f"- **Batches Passed**: `{payload['batches_passed']}/{payload['batches_total']}`",
        f"- **1080p Screenshots Captured**: `{exact_res_count}/{len(shots)}` exact `{target_res[0]}x{target_res[1]}`",
        f"- **Automated Visual Flags**: `{len(flagged)}`",
        f"- **Total Wall Time**: `{total_wall:.1f}s`",
        "",
        "## Scene-by-Scene 1080p Metrics",
        "",
        "| # | Scene | Mode | Resolution | Mean Luma | Std Luma | Black% | Clip% | Magenta% | Flags | Description |",
        "|---:|---|---|---|---:|---:|---:|---:|---:|---|---|",
    ]
    for s in shots:
        flags_str = ", ".join(s.flags) if s.flags else "OK"
        desc = SCENE_DESCRIPTIONS.get(s.name, "")
        lines.append(
            f"| {s.seq:02d} | `{s.name}` | {s.mode} | {s.width}x{s.height} | "
            f"{s.mean_luma:.1f} | {s.std_luma:.1f} | {s.black_ratio*100:.1f}% | "
            f"{s.clipped_ratio*100:.1f}% | {s.magenta_ratio*100:.2f}% | {flags_str} | {desc} |"
        )

    # Check sealed-cave day vs night lighting consistency
    by_name = {s.name: s for s in shots}
    if "cave_day_lit" in by_name and "cave_night_lit" in by_name:
        dl = by_name["cave_day_lit"].mean_luma
        nl = by_name["cave_night_lit"].mean_luma
        drift = abs(dl - nl)
        lines.extend([
            "",
            "## Underground Cave Lighting Consistency Check",
            "",
            f"- `cave_day_unlit` mean_luma = `{by_name.get('cave_day_unlit').mean_luma:.1f}`" if "cave_day_unlit" in by_name else "",
            f"- `cave_day_lit` mean_luma = `{dl:.1f}` vs `cave_night_lit` mean_luma = `{nl:.1f}` (day/night drift = `{drift:.1f}`)",
            f"- **Verdict**: `{'CAVE_DAY_NIGHT_LEAK_DETECTED' if drift > 15.0 else 'CONSISTENT'}` (a sealed cave 18 blocks underground should not shift brightness significantly between noon and midnight)",
        ])

    lines.extend(["", "## Batch Execution & Engine Warnings", ""])
    for b in batch_summaries:
        lines.append(
            f"- **{b['batch_id']}** (`biome={b['biome']}`, `seed={b['seed']}`): "
            f"`{'PASS' if b['passed'] else 'FAIL'}` | exit=`{b['exit_code']}` | "
            f"wall=`{b['wall_seconds']:.1f}s` | panics=`{b['panics']}` | "
            f"ecs_warnings=`{b['ecs_warnings']}`"
        )
        for w in b.get("ecs_warning_samples", [])[:3]:
            lines.append(f"  - Warn: `{w}`")

    md_path = out_dir / "visual_1080p_report.md"
    md_path.write_text("\n".join(lines) + "\n", "utf-8")
    return md_path, json_path


def main() -> int:
    ap = argparse.ArgumentParser(description="Run 1080p multi-scene visual QA for STARFORGE.")
    ap.add_argument("--bin", dest="binary", default=None, help="Path to compiled starforge-bevy binary")
    ap.add_argument("--out", default="target/playtest_visual_1080p", help="Output directory")
    ap.add_argument("--res", default="1920x1080", help="Target resolution WxH (default: 1920x1080)")
    ap.add_argument("--no-fast", action="store_true", help="Disable --sim-fast (recommended only on real GPU)")
    ap.add_argument("--full-gfx", action="store_true", help="Do not pass --clouds-off --simulate-low-device (real GPU)")
    ap.add_argument("--timeout", type=int, default=300, help="Per-batch timeout in seconds")
    ap.add_argument("--resume", action="store_true", help="Reuse already-passed batches in --out")
    ap.add_argument("--batches", default="", help="Optional comma-separated batch_id filter")
    args = ap.parse_args()

    w_str, h_str = args.res.lower().split("x")
    target_res = (int(w_str), int(h_str))
    repo_dir = project_root()
    out_dir = Path(args.out).resolve()
    merged_shots_dir = out_dir / "screenshots"
    merged_shots_dir.mkdir(parents=True, exist_ok=True)

    t0 = time.monotonic()
    merged_entries: list[dict[str, Any]] = []
    batch_summaries: list[dict[str, Any]] = []
    seq = 0

    selected = {b.strip() for b in args.batches.split(",") if b.strip()}
    batches = [b for b in DEFAULT_BATCHES if not selected or b["batch_id"] in selected]
    for batch in batches:
        b_dir = out_dir / "batches" / batch["batch_id"]
        extra_flags = [
            "--sim-res",
            f"{target_res[0]}x{target_res[1]}",
            "--visual-scenes",
            ",".join(batch["scenes"]),
        ]
        if not args.no_fast:
            extra_flags.append("--sim-fast")
        if not args.full_gfx:
            extra_flags.extend(["--clouds-off", "--simulate-low-device"])

        cached_summary = None
        summary_file = b_dir / "summary.json"
        if args.resume and summary_file.is_file():
            try:
                cand = json.loads(summary_file.read_text("utf-8"))
                if cand.get("overall_pass") and len(cand.get("screenshots", [])) >= len(batch["scenes"]):
                    cached_summary = cand
            except Exception:
                cached_summary = None

        if cached_summary is not None:
            print(f"[visual_1080p] Reusing passed batch {batch['batch_id']} (--resume)", flush=True)
            log_text = (b_dir / "process.log").read_text("utf-8", errors="replace") if (b_dir / "process.log").is_file() else ""
            from playtest_lib import ECS_WARN_RE, PANIC_RE
            panics = [ln for ln in log_text.splitlines() if PANIC_RE.search(ln)]
            ecs_warns = [ln for ln in log_text.splitlines() if ECS_WARN_RE.search(ln)]
            batch_summaries.append(
                {
                    "batch_id": batch["batch_id"],
                    "biome": batch["biome"],
                    "seed": batch["seed"],
                    "scenes": batch["scenes"],
                    "passed": True,
                    "exit_code": 0,
                    "wall_seconds": round(float(cached_summary.get("wall_seconds", 0.0)), 2),
                    "panics": len(panics),
                    "ecs_warnings": len(ecs_warns),
                    "ecs_warning_samples": ecs_warns[:5],
                }
            )
            shot_list = cached_summary.get("screenshots", [])
        else:
            print(
                f"[visual_1080p] Running {batch['batch_id']} "
                f"(biome={batch['biome']}, scenes={batch['scenes']}) @ {target_res[0]}x{target_res[1]}...",
                flush=True,
            )
            res = run_playtest_invocation(
                repo_dir=repo_dir,
                run_id=batch["batch_id"],
                mode_flag="--visual-1080p",
                mode_name="visual_1080p",
                out_dir=b_dir,
                seed=batch["seed"],
                biome=batch["biome"],
                difficulty="normal",
                no_capture=False,
                max_frames=120,
                extra_flags=extra_flags,
                binary=args.binary,
                release=False,
                timeout_sec=args.timeout,
            )
            batch_summaries.append(
                {
                    "batch_id": batch["batch_id"],
                    "biome": batch["biome"],
                    "seed": batch["seed"],
                    "scenes": batch["scenes"],
                    "passed": res.passed,
                    "exit_code": res.exit_code,
                    "wall_seconds": round(res.wall_seconds, 2),
                    "panics": len(res.panics),
                    "ecs_warnings": len(res.ecs_warnings),
                    "ecs_warning_samples": res.ecs_warnings[:5],
                }
            )
            shot_list = res.summary.get("screenshots", []) if res.summary else []

        # Copy captured 1080p PNGs into the unified screenshots/ folder with continuous sequence numbers
        if isinstance(shot_list, list):
            for entry in shot_list:
                seq += 1
                src_file = b_dir / entry["file"]
                dst_name = f"{seq:02d}_{entry['name']}.png"
                dst_rel = f"screenshots/{dst_name}"
                if src_file.is_file():
                    shutil.copy2(src_file, out_dir / dst_rel)
                merged_entries.append(
                    {
                        "seq": seq,
                        "name": entry["name"],
                        "phase": entry.get("phase", ""),
                        "frame": entry.get("frame", 0),
                        "file": dst_rel,
                        "mode": entry.get("mode", "Unknown"),
                    }
                )

    shots, _ = analyze_screenshots(out_dir, merged_entries, expected_res=target_res)
    contact_sheet = build_hi_res_contact_sheet(out_dir, shots)
    total_wall = time.monotonic() - t0
    md_path, json_path = write_visual_report(
        out_dir, target_res, batch_summaries, shots, contact_sheet, total_wall
    )

    print(f"\n[visual_1080p] Report: {md_path}")
    print(f"[visual_1080p] JSON:   {json_path}")
    if contact_sheet:
        print(f"[visual_1080p] Sheet:  {contact_sheet}")

    data = json.loads(json_path.read_text("utf-8"))
    return 0 if data["overall_pass"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
