"""Offline count model of src/lod.rs build_selection and usable at 5a47a75.

No GPU timing, frustum, residency, mesh content or upload simulation.
Run with Python 3.10+. Coordinates are integer world blocks.
"""
from math import isqrt
from statistics import median


def selection(x, z, detail, radius=512, split=8):
    """Return target and build-eligible sets of (level, origin x, origin z)."""
    targets, eligible = set(), set()
    extent = radius * 16
    half = max(0, detail * 16 - 8)

    def visit(a, b, level):
        side = 16 << level
        dx = max(a - x, x - a - side, 0)
        dz = max(b - z, z - b - side, 0)
        d2 = dx * dx + dz * dz
        if d2 > extent * extent:
            return
        if x-half <= a and a+side <= x+half and z-half <= b and b+side <= z+half:
            return
        overlap = (half > 0 and a < x+half and a+side > x-half
                   and b < z+half and b+side > z-half)
        key = (level, a, b)
        if level and isqrt(d2) < max(detail * 16 + 16, side * split):
            if not overlap:
                eligible.add(key)
            for i in (a, a + side // 2):
                for j in (b, b + side // 2):
                    visit(i, j, level - 1)
        else:
            targets.add(key)
            eligible.add(key)

    root = 16 << 6
    for i in range((x-extent)//root, (x+extent)//root + 1):
        for j in range((z-extent)//root, (z+extent)//root + 1):
            visit(i*root, j*root, 6)
    return targets, eligible


def main():
    print("detail radius split  targets eligible  median_targets median_added level0_to_3 level0_to_1")
    for d, r, s in [(6, 512, 8), (10, 512, 8), (16, 512, 8),
                    (10, 256, 8), (10, 512, 6), (10, 256, 6)]:
        targets, eligible = selection(96, 96, d, r, s)
        counts, added = [len(targets)], []
        prev = eligible
        for step in range(1, 65):
            leaves, jobs = selection(96 + 16*step, 96, d, r, s)
            counts.append(len(leaves))
            added.append(len(jobs - prev))
            prev = jobs
        print(d, r, s, len(targets), len(eligible), median(counts), median(added),
              sum(level <= 3 for level, _, _ in targets),
              sum(level <= 1 for level, _, _ in targets))


if __name__ == "__main__":
    main()
