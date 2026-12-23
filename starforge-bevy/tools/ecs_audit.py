"""Read --ecs-audit output. No external Python packages required."""
import argparse
import csv
import json
import math
from collections import Counter, defaultdict
from itertools import combinations
from pathlib import Path


def read(path):
    data = defaultdict(list)
    with path.open(encoding='utf-8', errors='replace') as log:
        for line in log:
            if line.startswith('ECS_'):
                key, _, payload = line.partition(' ')
                try:
                    data[key[4:]].append(json.loads(payload))
                except json.JSONDecodeError:
                    continue
    if not data['NAME']:
        raise ValueError('No ECS systems found. Run the game with --ecs-audit.')
    return data


def quantile(samples, q):
    if not samples:
        return ''
    return round(sorted(samples)[math.ceil(q * len(samples)) - 1] / 1000, 2)


def ordered_pairs(data, keys):
    """Expand nested set membership and follow order through unmeasured systems."""
    members = defaultdict(set)
    orders = []
    for s, tag, a, b in data['EDGE']:
        if tag == 'member':
            members[s, a].add((s, b))
        elif tag == 'order':
            orders.append(((s, a), (s, b)))

    def reachable(graph, node):
        seen = set()
        todo = list(graph[node])
        while todo:
            current = todo.pop()
            if current not in seen:
                seen.add(current)
                todo.extend(graph[current] - seen)
        return seen

    def expand(node):
        if node[1].startswith('System('):
            return {node}
        return {n for n in reachable(members, node) if n[1].startswith('System(')}

    graph = defaultdict(set)
    for a, b in orders:
        targets = expand(b)
        for source in expand(a):
            graph[source].update(targets)
    ids = {(s, 'System(' + k + ')'): i for (s, k), i in keys.items()}
    return {(i, ids[n]) for node, i in ids.items() for n in reachable(graph, node) if n in ids}


def summarize(data, dest, skip=0):
    dest.mkdir(exist_ok=True, parents=True)
    names = {i: n.removeprefix('starforge_bevy::') for i, _, _, n in data['NAME']}
    keys = {(s, k): i for i, s, k, _ in data['NAME']}
    scopes = {i: s for i, s, _, _ in data['NAME']}
    access = {keys[s, k]: items for s, k, items in data['ACCESS'] if (s, k) in keys}
    conflicts = {tuple(sorted((keys[s, a], keys[s, b]))): items
                 for s, a, b, items in data['CONFLICT'] if (s, a) in keys and (s, b) in keys}
    ordered = ordered_pairs(data, keys)
    unordered = {pair for pair in conflicts if pair not in ordered and pair[::-1] not in ordered}
    samples = defaultdict(list)
    frames = Counter()
    overlaps = Counter()
    metrics = []
    resources = ('Player', 'UiState', 'Transform', 'FlightMode', 'World')
    for state, frame, spans in data['FRAME']:
        frames[state] += 1
        if frames[state] <= skip:
            continue
        update = sorted((start, stop, i) for i, start, stop in spans if scopes[i] == 'Update')
        if update:
            ids = sorted({i for _, _, i in update})
            pairs = [conflicts[pair] for pair in combinations(ids, 2) if pair in conflicts]
            counts = Counter(item.split('::')[-1] for pair in pairs for item in pair)
            end = union = total = 0
            for start, stop, _ in update:
                union += max(0, stop - max(start, end))
                total += stop - start
                end = max(end, stop)
            metrics.append([state, frame, len(ids), len(pairs), *(counts[r] for r in resources),
                            total / 1000, union / 1000, (end - update[0][0]) / 1000,
                            sum(pair in unordered for pair in combinations(ids, 2))])
        active = []
        for i, start, stop in sorted(spans, key=lambda span: span[1]):
            samples[state, i].append(stop - start)
            active = [(j, end) for j, end in active if end > start]
            for j, end in active:
                if scopes[i] == scopes[j]:
                    overlaps[state, *sorted((i, j))] += 1
            active.append((i, stop))
    print('frames', dict(frames), 'skipped per state', skip)
    with (dest / 'frames.csv').open('w', newline='', encoding='utf-8-sig') as file:
        rows = csv.writer(file)
        rows.writerow(['phase', 'frame', 'update_systems', 'incompatible_pairs', *resources,
                       'sum_us', 'union_us', 'span_us', 'unordered_conflicts'])
        rows.writerows(metrics)
    with (dest / 'systems.csv').open('w', newline='', encoding='utf-8-sig') as file:
        rows = csv.writer(file)
        rows.writerow(['phase', 'schedule', 'id', 'system', 'calls', 'p50_us', 'p95_us', 'max_us', 'access'])
        for i, name in names.items():
            for state in (['Render'] if scopes[i] in ('Render', 'RenderStartup', 'Core3d') else ['Menu', 'Loading', 'Playing']):
                a = samples[state, i]
                items = access.get(i)
                rows.writerow([state, scopes[i], i, name, len(a), quantile(a, .5), quantile(a, .95),
                               quantile(a, 1), '; '.join(t + ' ' + n for t, n in items) if items is not None else '* or unavailable'])
    with (dest / 'conflicts.csv').open('w', newline='', encoding='utf-8-sig') as file:
        rows = csv.writer(file)
        rows.writerow(['schedule', 'id1', 'system1', 'id2', 'system2', 'conflicts', 'order'])
        for (i, j), items in conflicts.items():
            rows.writerow([scopes[i], i, names[i], j, names[j], '; '.join(items),
                           '1->2' if (i, j) in ordered else '2->1' if (j, i) in ordered else 'unspecified'])
    with (dest / 'ordered.csv').open('w', newline='', encoding='utf-8-sig') as file:
        rows = csv.writer(file)
        rows.writerow(['schedule', 'before', 'after', 'access'])
        for i, j in sorted(ordered):
            pair = tuple(sorted((i, j)))
            status = 'unknown' if i not in access or j not in access else (
                'incompatible' if pair in conflicts else 'compatible')
            rows.writerow([scopes[i], names[i], names[j], status])
    with (dest / 'overlap.csv').open('w', newline='', encoding='utf-8-sig') as file:
        rows = csv.writer(file)
        rows.writerow(['phase', 'schedule', 'system1', 'system2', 'overlapping_calls'])
        for (state, i, j), count in overlaps.items():
            rows.writerow([state, scopes[i], names[i], names[j], count])
    with (dest / 'graph.csv').open('w', newline='', encoding='utf-8-sig') as file:
        rows = csv.writer(file)
        labels = {(s, 'Set(' + k + ')'): n for s, k, n in data['SET']}
        labels.update({(s, 'System(' + k + ')'): names[i] for (s, k), i in keys.items()})
        rows.writerow(['schedule', 'edge', 'from_id', 'from_name', 'to_id', 'to_name'])
        for s, tag, a, b in data['EDGE']:
            rows.writerow([s, tag, a, labels.get((s, a), ''), b, labels.get((s, b), '')])
    for scope in sorted(set(scopes.values())):
        ids = [i for i in names if scopes[i] == scope and i in access]
        pairs = [conflicts[i, j] for i, j in combinations(sorted(ids), 2) if (i, j) in conflicts]
        print(scope, len(ids), 'systems', len(pairs), 'incompatible pairs',
              Counter(item for pair in pairs for item in pair).most_common(5))
    for state in ['Playing', 'Render']:
        values = [(quantile(a, .5), quantile(a, .95), len(a), names[i])
                  for (s, i), a in samples.items() if s == state and a]
        print(state, 'p50_us p95_us calls system')
        for row in sorted(values, reverse=True)[:15]:
            print(*row)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('log', type=Path)
    parser.add_argument('out', type=Path)
    parser.add_argument('--skip', type=int, default=0, help='skip N samples at the start of each phase')
    args = parser.parse_args()
    summarize(read(args.log), args.out, args.skip)
