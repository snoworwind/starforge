"""Convert a single --ecs-timeline run to Perfetto JSON and Update gap CSV."""
import argparse
import csv
import json
from pathlib import Path
from ecs_audit import read


def export(data, dest):
    dest.mkdir(parents=True, exist_ok=True)
    names = {i: (s, name.removeprefix('starforge_bevy::')) for i, s, _, name in data['NAME']}
    lanes = {(state, frame): ids for state, frame, ids in data['LANES']}
    if not lanes:
        raise ValueError('No thread IDs. Start the game with --ecs-timeline.')
    events = []
    for tid, name in data['THREAD']:
        events.append(dict(ph='M', name='thread_name', pid=1, tid=tid,
                           args={'name': f'{name or "unnamed"} [{tid}]'}))
    with (dest / 'gaps.csv').open('w', newline='', encoding='utf-8-sig') as file:
        rows = csv.writer(file)
        rows.writerow(['state', 'frame', 'gap_us', 'after', 'before', 'start_us'])
        for state, frame, spans in data['FRAME']:
            threads = lanes.get((state, frame))
            if threads is None or len(threads) != len(spans):
                raise ValueError(f'Incomplete thread sample at {state} {frame}')
            update = []
            for (i, start, stop), tid in zip(spans, threads):
                scope, name = names[i]
                events.append(dict(ph='X', name=name, cat=scope, pid=1, tid=tid,
                                   ts=start / 1000, dur=(stop - start) / 1000,
                                   args=dict(state=state, frame=frame, system=i)))
                if scope == 'Update':
                    update.append((start, stop, name))
            # Holes in the interval union are unobserved time, not necessarily idle CPU.
            last = None
            end = 0
            for start, stop, name in sorted(update):
                if last is not None and start > end:
                    rows.writerow([state, frame, (start - end) / 1000, last, name, end / 1000])
                if stop > end:
                    last, end = name, stop
    with (dest / 'trace.json').open('w', encoding='utf-8') as file:
        json.dump({'traceEvents': events}, file, separators=(',', ':'))
    print(len(events), 'trace events')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('log', type=Path)
    parser.add_argument('out', type=Path)
    args = parser.parse_args()
    export(read(args.log), args.out)
