"""Check the Windows download layout, excluded local files and checksums."""

import hashlib
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import zipfile

from package_release import WINDOWS_TARGET, package_release


class PackageReleaseTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="starforge-package-test-")
        self.addCleanup(self.temporary.cleanup)
        self.repo = Path(self.temporary.name)
        subprocess.run(["git", "init", "-q", str(self.repo)], check=True)
        self.files = {
            "assets/models/creatures/test.gltf": b"model",
            "assets/shaders/test.wesl": b"shader",
            "assets/licenses/test.txt": b"asset license",
            "assets/fonts/test.ttf": b"font",
            "assets/audio/test.wav": b"audio",
            "assets/voyage/ships/striker.glb": b"ship",
            "docs/voyage/README.md": b"traveller guide",
            "src/voyage/dem/SOURCES.md": b"elevation credits",
            "THIRD_PARTY_NOTICES.md": b"components",
            "FRONTIER_EXPANSION.md": b"guild",
            "README.md": b"instructions",
            "CREDITS.md": b"credits",
            "LICENSE": b"MIT",
            "RELEASING.md": b"release instructions",
        }
        for relative, content in self.files.items():
            path = self.repo / "starforge-bevy" / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
        # Exercise real launcher templates, including CRLF conversion on Linux.
        templates = Path(__file__).resolve().parents[2] / "starforge-bevy/packaging/windows"
        shutil.copytree(templates, self.repo / "starforge-bevy/packaging/windows")
        subprocess.run(["git", "-c", "core.excludesfile=" + str(self.repo / ".git/info/exclude"),
                        "-C", str(self.repo), "add", "starforge-bevy"], check=True)
        # These files exist locally but must never enter the shipped package.
        for relative in ("assets/models/external/secret.glb", "assets/models/earth/scene.gltf",
                         "docs/voyage/local-review.png", "src/voyage/dem/earth.bin",
                         "assets/local-debug.txt", "saves/world.json"):
            path = self.repo / "starforge-bevy" / relative
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(b"local only")

    def test_windows_archive(self):
        binary = self.repo / "build" / "starforge-bevy.exe"
        binary.parent.mkdir()
        binary.write_bytes(b"test executable")
        archive = package_release(self.repo, "v0.1.0-rc.1", WINDOWS_TARGET, binary, self.repo / "dist")
        root = "starforge-v0.1.0-rc.1-" + WINDOWS_TARGET
        expected = {root + "/" + path for path in self.files}
        expected.update(root + "/" + name for name in (
            "starforge-bevy.exe", "Play.cmd", "Decks.cmd", "Window.cmd", "Earth.cmd", "Surface.cmd", "Coast.cmd", "Art-Audit.cmd",
            "Diagnose.cmd", "START-HERE.txt", "GPL-3", "LGPL-3", "CC0-1.0",
        ))
        with zipfile.ZipFile(archive) as packed:
            actual = {entry.filename for entry in packed.infolist() if not entry.is_dir()}
            self.assertEqual(packed.read(root + "/starforge-bevy.exe"), b"test executable")
            self.assertEqual(actual, expected)
        checksum = Path(str(archive) + ".sha256").read_bytes()
        expected_checksum = hashlib.sha256(archive.read_bytes()).hexdigest() + "  " + archive.name + "\n"
        self.assertEqual(checksum, expected_checksum.encode("utf-8"))

    def test_cross_build_launchers(self):
        binary = self.repo / "starforge-bevy.exe"
        binary.write_bytes(b"test executable")
        target = "x86_64-pc-windows-gnu"
        archive = package_release(self.repo, "v0.1.0", target, binary, self.repo / "dist")
        self.assertIn(target, archive.stem)
        with zipfile.ZipFile(archive) as packed:
            def contents(name):
                return packed.read(archive.stem + "/" + name)

            guide = contents("START-HERE.txt").decode("utf-8-sig")
            self.assertIn("地球地表", guide)
            self.assertIn("Window.cmd", guide)
            self.assertIn("舷窗", guide)
            self.assertIn("重现问题", guide)

            def check_logging(name, current, previous):
                script = contents(name).decode("ascii")
                self.assertNotIn("\n", script.replace("\r\n", ""))
                self.assertIn('if not defined WGPU_BACKEND set "WGPU_BACKEND=vulkan"', script)
                self.assertIn('set "RUST_BACKTRACE=1"', script)
                self.assertIn('set "log=logs\\' + current + '"', script)
                self.assertIn('move /y "%log%" "logs\\' + previous + '"', script)
                self.assertIn('call :run > "%log%" 2>&1\r\nif defined rc goto finished', script)
                self.assertIn('\r\n:nolog\r\n', script)
                self.assertIn('\r\ncall :run\r\n', script)
                self.assertIn('set "rc=%errorlevel%"\r\necho Exit code: %rc%', script)
                self.assertIn('exit /b %rc%', script)
                for filename in (current, previous):
                    self.assertIn("logs\\" + filename, guide)
                return script

            diagnostic = check_logging("Diagnose.cmd", "startup.log", "startup-previous.log")
            self.assertIn('".\\starforge-bevy.exe" --print-saves-dir', diagnostic)
            self.assertIn('set "RUST_LOG=', diagnostic)

            for name, args in (("Play.cmd", ""), ("Earth.cmd", " --voyage earth"),
                               ("Decks.cmd", " --voyage decks"),
                               ("Window.cmd", " --voyage window"),
                               ("Coast.cmd", " --voyage coast"),
                               ("Surface.cmd", " --voyage earth --voyage-walk")):
                script = check_logging(name, "last-run.log", "previous-run.log")
                self.assertEqual(script.count('".\\starforge-bevy.exe"'), 2)  # file check and one launch
                self.assertIn('".\\starforge-bevy.exe"' + args + "\r\n", script)
                self.assertNotIn("@ARGS@", script)
            self.assertIn(b" --art-audit", contents("Art-Audit.cmd"))

    def test_other_targets_are_rejected(self):
        with self.assertRaisesRegex(ValueError, "target"):
            package_release(self.repo, "v0.1.0", "x86_64-unknown-linux-gnu",
                            self.repo / "starforge-bevy.exe", self.repo / "dist")

    def test_missing_audio_bank_fails(self):
        binary = self.repo / "starforge-bevy.exe"
        binary.write_bytes(b"test executable")
        subprocess.run(["git", "rm", "--cached", "-q", "starforge-bevy/assets/audio/test.wav"],
                       cwd=self.repo, check=True)
        with self.assertRaisesRegex(ValueError, "audio"):
            package_release(self.repo, "v0.1.0", WINDOWS_TARGET, binary, self.repo / "dist")

    def test_missing_executable_fails(self):
        with self.assertRaisesRegex(ValueError, "executable"):
            package_release(self.repo, "v0.1.0", "x86_64-pc-windows-msvc",
                            self.repo / "starforge-bevy.exe", self.repo / "dist")

    def test_empty_executable_fails(self):
        binary = self.repo / "starforge-bevy.exe"
        binary.touch()
        with self.assertRaisesRegex(ValueError, "executable"):
            package_release(self.repo, "v0.1.0", WINDOWS_TARGET, binary, self.repo / "dist")

    def test_unsafe_tag_fails(self):
        with self.assertRaisesRegex(ValueError, "version tag"):
            package_release(self.repo, "../../escape", "x86_64-pc-windows-msvc",
                            self.repo / "starforge-bevy.exe", self.repo / "dist")


if __name__ == "__main__":
    unittest.main()
