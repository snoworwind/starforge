#!/usr/bin/env python3
"""Validate terrain, water and planet fragments without opening a GPU device.

Run `python3 tools/validate_shaders.py` from any directory. Reuse a native
`cargo build --locked --message-format=json` log with `--artifacts FILE`.
The matching rustc, Cargo outputs and Bevy shader sources must still exist.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
from typing import Iterable

ROOT = Path(__file__).resolve().parents[1]
SHADER_CRATES = {"bevy_pbr", "bevy_render", "bevy_core_pipeline", "bevy_light"}


def compiler_args(messages: Iterable[str]) -> tuple[list[str], dict[str, str]]:
    """Use the actual build graph, including Cargo's per-crate output directories."""
    libraries = {}
    sources = {}
    directories = set()
    for line in messages:
        if not line.startswith("{"):
            continue
        event = json.loads(line)
        if event["reason"] == "build-finished" and not event["success"]:
            raise SystemExit("Cargo reported a failed build")
        if event["reason"] != "compiler-artifact":
            continue
        name = event["target"]["name"]
        for filename in event["filenames"]:
            path = Path(filename)
            if path.suffix in (".rlib", ".so", ".dylib", ".dll"):
                directories.add(path.parent)
            if path.suffix != ".rlib":
                continue
            if name in SHADER_CRATES:
                sources[name] = str(Path(event["manifest_path"]).parent / "src")
            if name in ("wesl", "naga"):
                libraries[name] = path

    missing = (SHADER_CRATES - sources.keys()) | ({"wesl", "naga"} - libraries.keys())
    if missing:
        raise SystemExit(f"Missing Cargo build artifacts for {', '.join(sorted(missing))}")
    args = [f"-Ldependency={path}" for path in sorted(directories)]
    args += [f"--extern={name}={path}" for name, path in libraries.items()]
    return args, sources


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--artifacts", type=Path, help="reuse a native Cargo build's JSON log")
    options = parser.parse_args()
    with TemporaryDirectory(prefix="starforge-shaders-") as temp:
        directory = Path(temp)
        log = options.artifacts
        if log is None:
            log = directory / "build.jsonl"
            with log.open("wb") as output:
                subprocess.run(
                    ["cargo", "build", "--locked", "-p", "starforge-bevy",
                     "--message-format=json-render-diagnostics"],
                    cwd=ROOT, stdout=output, check=True,
                )
        with log.open(encoding="utf-8") as messages:
            args, sources = compiler_args(messages)

        # The dependency list can exceed the Windows command line length limit.
        response = directory / "deps.rsp"
        response.write_text("\n".join(args) + "\n", encoding="utf-8")
        binary = directory / ("validate_shaders.exe" if os.name == "nt" else "validate_shaders")
        subprocess.run(
            [os.environ.get("RUSTC", "rustc"), "--edition=2024", f"@{response}",
             ROOT / "tools/validate_shaders.rs", "-o", binary],
            cwd=ROOT, check=True,
        )
        env = dict(os.environ, **{f"SHADER_SRC_{k}": v for k, v in sources.items()})
        return subprocess.run([binary], cwd=ROOT, env=env).returncode


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.CalledProcessError, json.JSONDecodeError) as error:
        sys.exit(str(error))
