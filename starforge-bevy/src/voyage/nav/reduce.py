"""Build the offline Sol ephemeris. See SOURCES.md for the input and units."""

import hashlib
from pathlib import Path
import struct
import sys

# Input is a pin of DE440s, a DAF with one summary record, little-endian
# type 2 SPKs. The packed coefficient directory uses Starforge's body order.
SHA = "c1c7feeab882263fc493a9d5a5b2ddd71b54826cdf65d8d17a76126b260a49f2"
FIRST, LAST = -949060800, 3787041600  # seconds from J2000 TDB
ORDER = (1, 2, 3, 301, 4, 5, 6, 7, 8, 10, 9)
ENTRY = struct.Struct("<IBB14s")


def segments(spk):
    """Select complete records and yield three coefficient arrays per record."""
    offset = (struct.unpack_from("<I", spk, 76)[0] - 1) * 1024
    nxt, _, total = struct.unpack_from("<3d", spk, offset)
    assert not nxt
    for i in range(int(total)):
        target, origin, frame, kind, start, end = struct.unpack_from(
            "<6i", spk, offset + 40 + 40 * i
        )
        if target not in (*ORDER, 399):
            continue
        assert frame == 1 and kind == 2
        epoch, step, size, count = struct.unpack_from("<4d", spk, (end - 4) * 8)
        a, b = (int((date - epoch) / step) for date in (FIRST, LAST))
        assert 0 <= a < b <= count
        assert epoch + a * step == FIRST and epoch + b * step == LAST
        records = []
        block = struct.Struct(f"<{int(size)}d")
        n = (int(size) - 2) // 3
        for j in range(a, b):
            record = block.unpack_from(spk, (start - 1) * 8 + j * block.size)
            assert record[0] == epoch + (j + 0.5) * step and record[1] * 2 == step
            records.append([record[k : k + n] for k in range(2, len(record), n)])
        yield target, (origin, int(step / 86400), records)


def quantize(rows):
    # Convert km to integer metres. T_n(x) has magnitude <= 1 throughout
    # each interval, so the sum of absolute rounding errors is a bound.
    axes = [axis for row in rows for axis in row]
    terms = [[round(x * 1000) for x in axis] for axis in axes]
    error = max(
        sum(abs(1000 * x - y) for x, y in zip(axis, rounded))
        for axis, rounded in zip(axes, terms)
    )
    assert error < 7.0
    peaks = [max(map(abs, col)) for col in zip(*terms)]
    while peaks[-1] == 0:
        peaks.pop()
    # Include a sign bit and round up to whole bytes.
    widths = [(peak.bit_length() + 8) // 8 for peak in peaks]
    assert len(widths) <= 14 and max(widths) <= 8
    return terms, widths, error


def build(spk):
    if hashlib.sha256(spk).hexdigest() != SHA:
        raise ValueError("Expected the DE440s SPK specified in SOURCES.md")
    data = dict(segments(spk))
    packed = bytearray(ENTRY.size * len(ORDER))
    for slot, target in enumerate(ORDER):
        origin, days, rows = data[target]
        assert origin == (3 if target == 301 else 0)
        if target == 301:
            # Store the Earth -> Moon separation. Neither original SPK
            # series is centered on Earth. Both use the Earth-Moon barycenter.
            for row, earth in zip(rows, data[399][2], strict=True):
                for k in range(3):
                    row[k] = [x - y for x, y in zip(row[k], earth[k], strict=True)]
        terms, widths, error = quantize(rows)
        ENTRY.pack_into(
            packed, slot * ENTRY.size, len(packed), days, sum(widths), bytes(reversed(widths))
        )
        for axis in terms:
            for x, w in reversed(list(zip(axis, widths))):
                packed.extend(x.to_bytes(w, "little", signed=True))
        print(target, days, sum(widths), "max error per axis (m)", round(error, 3))
    return packed


if __name__ == "__main__":
    output = Path(__file__).with_name("de440.bin")
    output.write_bytes(build(Path(sys.argv[1]).read_bytes()))
