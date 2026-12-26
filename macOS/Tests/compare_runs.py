"""Measure the current profile only, with no emulator or historical baseline."""
import argparse
import json
import math
from pathlib import Path
import statistics
import tempfile

from compare import candidate
from gameplay import signatures, summarize
from graphics import run
from profile_player import APP, ROOT
from qualification import initialize
from smoke import cpu_video_test, video_test

RESULTS = ROOT / 'target/lab/results'
METRICS = ('vi_per_s', 'p99_ms', 'peak_mib', 'cpu_us_per_field', 'over_25ms', 'over_50ms', 'audio_empty')


def verify_cpu_progress(images):
    for stage in ('vi', 'final'):
        if len({row[4] for row in images[stage] if row[3] and row[0] >= 30}) < 2:
            raise ValueError(f'No changing CPU output at {stage} after startup')


def summarize_current(rows, plan):
    if (plan.get('schema') != 2 or plan.get('kind') != 'candidate-only' or
            not 1 <= len(rows) <= 10 or len(rows) != plan['repetitions']):
        raise ValueError('Invalid candidate measurement')
    if (plan.get('workload') not in ('fill16', 'cpu') or not 180 <= plan['fields'] <= 7200
            or type(plan.get('fast')) is not bool or {'reference', 'pairs', 'side'} & plan.keys()):
        raise ValueError('Unexpected measurement configuration')
    for i, row in enumerate(rows):
        if (row.get('run') != i or row.get('candidate') != plan['candidate'] or
                row.get('fields') != plan['fields'] or row.get('scanouts') != plan['fields'] or
                row.get('readback') is not False or 'side' in row or 'reference' in row):
            raise ValueError('Mixed candidate or incomplete run')
        if any(type(row[k]) not in (float, int) or not math.isfinite(row[k]) or row[k] < 0 for k in (*METRICS, 'worst_ms')):
            raise ValueError('Invalid metric')
        if min(row[k] for k in METRICS[:4]) == 0:
            raise ValueError('Missing performance observation')
    return dict(schema=2, repetitions=len(rows), workload=plan['workload'], fast=plan['fast'],
                medians={k: statistics.median(row[k] for row in rows) for k in METRICS},
                worst_ms=max(row['worst_ms'] for row in rows))


def measure(args):
    from compare import sha
    RESULTS.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix='measure-', dir=RESULTS))
    print('Run ID', out.name, flush=True)
    image = cpu_video_test() if args.workload == 'cpu' else video_test(fill=True)
    plan = dict(schema=2, kind='candidate-only', candidate=candidate(), fields=args.fields,
                repetitions=args.repeat, workload=args.workload, image_sha256=sha(image), fast=args.fast)
    (out / 'manifest.json').write_text(json.dumps(plan))
    options = dict(upscale=1, vsync=not args.fast)
    rows = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        folder = root / 'validate'
        check = run(APP, initialize(folder, image=image), 'kosmickrisp', folder, fields=100,
                    options=options, uncapped=args.fast)
        samples = signatures(check)
        if args.workload == 'cpu':
            verify_cpu_progress(samples)
        with (out / 'rows.jsonl').open('x') as stream:
            for i in range(args.repeat):
                folder = root / str(i)
                row = run(APP, initialize(folder, image=image), 'kosmickrisp', folder, fields=args.fields,
                          warmup=120, options=options, readback=False, uncapped=args.fast)
                if (row['profile'] != [1, 0] or row['gpu'] != check['gpu']
                        or row['allocator'] != 'lean' or candidate() != plan['candidate']):
                    raise ValueError('Unexpected candidate configuration')
                stats = summarize(row)
                entry = dict(run=i, candidate=plan['candidate'], readback=bool(row['images']),
                             cpu_us_per_field=stats['cpu_us_per_field'], peak_mib=stats['footprint'][2],
                             p99_ms=row['intervals_ms'][2])
                for key in ('fields', 'scanouts', 'vi_per_s', 'over_25ms', 'over_50ms', 'audio_empty', 'worst_ms'):
                    entry[key] = row[key]
                rows.append(entry)
                print(json.dumps(entry), file=stream, flush=True)
    report = summarize_current(rows, plan)
    (out / 'summary.json').write_text(json.dumps(report, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--workload', choices=['fill16', 'cpu'], default='fill16')
    parser.add_argument('--fast', action='store_true')
    parser.add_argument('--fields', default=600, type=int, choices=range(180, 7201), metavar='180..7200')
    parser.add_argument('--repeat', default=5, type=int, choices=range(1, 11))
    measure(parser.parse_args())
