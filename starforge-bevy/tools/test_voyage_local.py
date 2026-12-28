"""Run python3 tools/test_voyage_local.py without a tile cache or network."""
from contextlib import redirect_stderr, redirect_stdout
from io import BytesIO, StringIO
from pathlib import Path
import struct
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

import numpy as np

if __package__:
    from . import voyage_local as local
else:
    import voyage_local as local


class SurveyTests(unittest.TestCase):
    def test_plane_across_dateline_and_resolution_change(self):
        # A sloping plane exposes half-post shifts, flipped axes and seam gaps.
        lat, lon = 50.0, 179.96
        widths = {49: 3600, 50: 2400}

        def plane(cache, south, west, start, stop, offline):
            width = widths[south]
            dx = west - lon + np.arange(width) / width
            dy = south + 1 - lat - np.arange(start, stop) / 3600
            return (2400 + 620*dx + 470*dy[:, None]).astype(np.float32)

        with patch.object(local, "tile", side_effect=plane):
            header, *layers = local.chart(None, lat, lon, True)
        east = local.METRES * np.cos(np.deg2rad(lat))
        np.testing.assert_allclose(struct.unpack("<ddd", header), [lat, lon, east])
        self.assertEqual(len(layers), 2)
        for step, grid in zip((112, 32), layers):
            axis = np.arange(-256, 257) * step
            wanted = 2400 + 620*axis/east - 470*axis[:, None]/local.METRES
            actual = np.frombuffer(grid, dtype="<i2").reshape(513, 513)
            np.testing.assert_allclose(actual, wanted, rtol=0, atol=0.502)

    def test_water_cache_wraps_both_directions(self):
        with TemporaryDirectory() as directory, redirect_stderr(StringIO()):
            cache = Path(directory)
            for lon, label in ((180, "W180"), (-181, "E179")):
                with patch.object(local, "download", return_value=False) as fetch:
                    self.assertIsNone(local.tile(cache, -1, lon, 0, 4, False))
                self.assertIn(f"S01_00_{label}_00", fetch.call_args[0][0])
                self.assertIsNone(local.tile(cache, -1, lon, 0, 4, True))

    def test_only_confirmed_missing_tile_becomes_water(self):
        key = "example.tif"
        xml = b"<Error><Code>NoSuchKey</Code><Key>example.tif</Key></Error>"

        def missing(body):
            return HTTPError("example", 404, "missing", {}, BytesIO(body))

        with patch.object(local, "urlopen", side_effect=missing(xml)):
            self.assertFalse(local.download(key, None))
        for body in (b"Not Found", xml.replace(b"example", b"other")):
            with patch.object(local, "urlopen", side_effect=missing(body)):
                with self.assertRaises(OSError):
                    local.download(key, None)
        with patch.object(local.time, "sleep"), patch.object(
                local, "urlopen", side_effect=TimeoutError()) as request:
            with self.assertRaises(OSError):
                local.download(key, None)
            self.assertEqual(request.call_count, 3)

    def test_rejects_invalid_input_and_preserves_existing_pack(self):
        with TemporaryDirectory() as directory, redirect_stderr(StringIO()):
            target = Path(directory) / "survey.bin"
            target.write_bytes(b"previous")
            args = ["--cache", directory, "--out", str(target), "--offline"]
            for invalid in (["--at", "83.1", "0"], ["--at", "0", "-181"],
                            ["--at", "nan", "0"], ["--at", "0", "0"]*65):
                with patch.object(local, "chart") as chart, self.assertRaises(SystemExit):
                    local.main(args + invalid)
                chart.assert_not_called()
            with self.assertRaises(SystemExit):
                local.main(args + ["--at", "0", "0"])
            self.assertEqual(target.read_bytes(), b"previous")

    def test_overlaps_and_dateline_aliases(self):
        with TemporaryDirectory() as directory, redirect_stderr(StringIO()), redirect_stdout(StringIO()):
            target = Path(directory) / "survey.bin"
            args = ["--cache", directory, "--out", str(target), "--offline"]
            with patch.object(local, "tile", return_value=None):
                local.main(args + ["--at", "83", "180", "--at", "83", "-179.999",
                                   "--at", "83", "-180"])
            record = 24 + 4 * 513**2
            data = target.read_bytes()
            self.assertEqual(len(data), 8 + 2*record)
            self.assertEqual(data[:8], b"SFSOL06\0")
            for offset, lon in ((8, -180), (8+record, -179.999)):
                self.assertEqual(struct.unpack_from("<dd", data, offset), (83, lon))
                self.assertEqual(data[offset+24:offset+record], bytes(record-24))


if __name__ == "__main__":
    unittest.main()
