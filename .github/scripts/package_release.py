"""Package STARFORGE for Windows using only versioned assets (Python 3.8+)."""

import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import tempfile


WINDOWS_TARGET = "x86_64-pc-windows-msvc"
WINDOWS_TARGETS = (WINDOWS_TARGET, "x86_64-pc-windows-gnu")
LAUNCHERS = {
    "Play.cmd": "",
    "Decks.cmd": " --voyage decks",
    "Window.cmd": " --voyage window",
    "Coast.cmd": " --voyage coast",
    "Earth.cmd": " --voyage earth",
    "Surface.cmd": " --voyage earth --voyage-walk",
}


def add_windows_files(source, package):
    """Use the same encoding and line endings on Windows and cross-build hosts."""
    def write_script(name, text):
        (package / name).write_bytes(text.replace("\n", "\r\n").encode("ascii"))

    template = (source / "launch.cmd.in").read_text(encoding="ascii")
    if template.count("@ARGS@") != 1:
        raise ValueError("Expected one argument slot in launch.cmd.in")
    for name, args in LAUNCHERS.items():
        write_script(name, template.replace("@ARGS@", args))
    for name in ("Art-Audit.cmd", "Diagnose.cmd"):
        write_script(name, (source / name).read_text(encoding="ascii"))
    guide = (source / "START-HERE.txt").read_text(encoding="utf-8-sig")
    (package / "START-HERE.txt").write_bytes(guide.replace("\n", "\r\n").encode("utf-8-sig"))
    for license_file in ("GPL-3", "LGPL-3", "CC0-1.0"):
        shutil.copyfile(source / license_file, package / license_file)


def package_release(repo, tag, target, binary, output):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?", tag):
        raise ValueError("Expected a version tag such as v0.1.0")
    if target not in WINDOWS_TARGETS:
        raise ValueError("Unsupported release target: " + target)
    binary = Path(binary).resolve()
    expected_name = "starforge-bevy.exe"
    if binary.name != expected_name or not binary.is_file() or binary.stat().st_size == 0:
        raise ValueError("Missing or invalid release executable: " + str(binary))

    repo = Path(repo).resolve()
    output = Path(output).resolve()
    tracked = subprocess.check_output(
        ["git", "ls-files", "-z", "--", "starforge-bevy/assets/",
         "starforge-bevy/docs/voyage/", "starforge-bevy/src/voyage/dem/SOURCES.md",
         "starforge-bevy/src/voyage/nav/SOURCES.md"], cwd=repo
    ).decode("utf-8").split("\0")
    assets = [
        path for path in tracked if path
        and not path.startswith((
            "starforge-bevy/assets/models/external/",
            "starforge-bevy/assets/models/earth/",
        ))
    ]
    for group in ("models", "audio", "shaders", "licenses", "voyage"):
        if not any(path.startswith("starforge-bevy/assets/" + group + "/") for path in assets):
            raise ValueError("No versioned assets in " + group)

    output.mkdir(parents=True, exist_ok=True)
    name = "starforge-{}-{}".format(tag, target)
    with tempfile.TemporaryDirectory(prefix="starforge-release-") as temporary:
        package = Path(temporary) / name
        package.mkdir()
        executable = package / expected_name
        shutil.copyfile(binary, executable)
        for relative in assets:
            destination = package / Path(relative).relative_to("starforge-bevy")
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(repo / relative, destination)
        for document in ("README.md", "CREDITS.md", "LICENSE", "RELEASING.md",
                         "THIRD_PARTY_NOTICES.md", "FRONTIER_EXPANSION.md"):
            shutil.copyfile(repo / "starforge-bevy" / document, package / document)
        add_windows_files(repo / "starforge-bevy/packaging/windows", package)
        archive = Path(shutil.make_archive(
            str(output / name), "zip", root_dir=temporary, base_dir=name
        ))

    digest = hashlib.sha256()
    with archive.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    # Use LF even on Windows so Linux's sha256sum can consume the manifest.
    Path(str(archive) + ".sha256").write_bytes(
        "{}  {}\n".format(digest.hexdigest(), archive.name).encode("utf-8")
    )
    return archive


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--target", required=True, choices=WINDOWS_TARGETS)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    arguments = parser.parse_args()
    repo = Path(__file__).resolve().parents[2]
    print(package_release(repo, arguments.tag, arguments.target, arguments.binary, arguments.output))


if __name__ == "__main__":
    main()
