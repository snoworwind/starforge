"""Measure render work overlapping an ECS Playing window and sampled table uploads."""
import argparse
from collections import defaultdict
from pathlib import Path
import re
from ecs_audit import read, quantile


def summarize(log):
    data = read(log)
    names = {i: n for i, _, _, n in data['NAME']}
    times = [a for phase, _, spans in data['FRAME'] if phase == 'Playing' for _, a, _ in spans]
    if not times:
        raise ValueError('Capture at least one Playing frame with --ecs-audit or --ecs-timeline')
    first = min(times)
    costs = defaultdict(list)
    for phase, _, spans in data['FRAME']:
        if phase != 'Render':
            continue
        for i, start, stop in spans:
            if start < first:
                continue
            name = names[i]
            if 'prepare_erased_assets' in name and '::materials::' in name:
                label = name.split('::')[-1].rstrip('>')
            elif name.endswith(('::shared::upload', '::driven::prepare')):
                label = name.split('::')[-1]
            else:
                continue
            costs[label].append(stop - start)
    print('Render after first Playing timestamp, microseconds')
    print('system calls p50 p95 max')
    for name, samples in sorted(costs.items()):
        print(name, len(samples), *(quantile(samples, q) for q in (.5, .95, 1)))
    rows = []
    for line in log.read_text(encoding='utf-8', errors='replace').splitlines():
        match = re.match(r'STARFORGE GPU tables bytes=(\d+) full=(\d+)', line)
        if match:
            rows.append(tuple(map(int, match.groups())))
    if rows:
        sent, full = map(sum, zip(*rows))
        print('Sampled GPU input tables including warmup', len(rows), 'samples,',
              sent, 'of', full, 'bytes,', sum(n == 0 for n, _ in rows), 'unchanged')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('log', type=Path)
    summarize(parser.parse_args().log)
