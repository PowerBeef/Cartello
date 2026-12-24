"""Matched, synthetic-only KosmicKrisp comparison of two symbolized players."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile

from graphics import run
from gameplay import summarize, signatures
from profile_player import APP, ROOT, uuid
from qualification import initialize
from smoke import video_test

RESULTS = ROOT / 'target/lab/results'
METRICS = ('vi_per_s', 'p99_ms', 'peak_mib', 'cpu_us_per_field', 'over_25ms', 'over_50ms', 'audio_empty')


def machine():
    def output(*command):
        return subprocess.check_output(command, text=True, timeout=40).strip()

    session = output('xcrun', 'swift', '-e', """
        import AppKit
        let p = ProcessInfo.processInfo
        print(p.thermalState.rawValue, p.isLowPowerModeEnabled, NSScreen.main?.maximumFramesPerSecond ?? 0)
    """).split()
    source = output('pmset', '-g', 'batt').splitlines()[0]
    return dict(os=platform.mac_ver()[0], arch=platform.machine(),
                chip=output('sysctl', '-n', 'machdep.cpu.brand_string'),
                memory_bytes=int(output('sysctl', '-n', 'hw.memsize')),
                xcode=output('xcodebuild', '-version'), rust=output('rustc', '--version'),
                power='AC' if 'AC Power' in source else 'battery' if 'Battery Power' in source else 'unknown',
                thermal_state=int(session[0]), low_power=session[1] == 'true', display_max_hz=int(session[2]))


def identity(app):
    contents = app.resolve() / 'Contents'
    build = json.loads((contents / 'Resources/core.json').read_text())
    if build['variant'] != 'profile':
        raise ValueError('Use separate profile builds')
    if hashlib.sha256((contents / 'Frameworks/libcartello.dylib').read_bytes()).hexdigest() != build['binary']:
        raise ValueError('Core has changed since packaging')
    runtime = hashlib.sha256((contents / 'Resources/build.json').read_bytes()).hexdigest()
    return dict(runtime=runtime, core=uuid(contents / 'Frameworks/libcartello.dylib'),
                player=uuid(contents / 'MacOS/CartelloPlayer'),
                mesa=json.loads((contents / 'Resources/Vulkan.lock.json').read_text())['mesa'],
                inputs=build)


def first_divergence(a, b):
    from itertools import zip_longest
    mismatches = []
    for stage in ('vi', 'final'):
        if not a[stage] or not b[stage]:
            raise ValueError('Missing image samples')
        for x, y in zip_longest(a[stage], b[stage]):
            if x != y:
                mismatches.append(dict(stage=stage, field=min(row[0] for row in (x, y) if row)))
                break
    return min(mismatches, key=lambda d: d['field'], default=None)


def summarize_pairs(rows, minimum=3.0):
    if not rows or len(rows) % 2 or not 0 < minimum < 100:
        raise ValueError('Incomplete pairs or invalid threshold')
    reference = rows[0]['workload']
    if reference.get('driver') != 'kosmickrisp' or not reference.get('image_id'):
        raise ValueError('Missing renderer or image check')
    values = {key: [] for key in METRICS}
    deltas = []
    for pos, r in enumerate(rows):
        expected = 'ABBA'[pos % 4]
        if (r['side'] != expected or r['pair'] != pos // 2 or r['workload'] != reference
                or r.get('diagnostic') is not False or r.get('error') or r.get('images')
                or r['fields'] != reference['fields'] or r['scanouts'] != r['fields']
                or not r['verified'] or r['vi_per_s'] <= 0
                or not all(math.isfinite(r[k]) and r[k] >= 0 for k in METRICS)):
            raise ValueError('Unmatched, failed, contaminated or incomplete run')
        for key in METRICS:
            values[key].append(r[key])
        if pos % 2:
            a, b = sorted(rows[pos-1:pos+1], key=lambda x: x['side'])
            deltas.append(100 * (b['vi_per_s'] / a['vi_per_s'] - 1))
    medians = {side: {k: statistics.median(v[i] for i, row in enumerate(rows) if row['side'] == side)
                      for k, v in values.items()} for side in 'AB'}
    a, b = medians['A'], medians['B']
    # Conservative screening rule. This is not a statistical confidence interval.
    flags = [k for k in ('p99_ms', 'peak_mib') if b[k] > a[k] * 1.05]
    flags += [k for k in ('over_25ms', 'over_50ms', 'audio_empty')
              if sum(r[k] for r in rows if r['side'] == 'B') > sum(r[k] for r in rows if r['side'] == 'A')]
    decision = 'inconclusive'
    if len(deltas) >= 5 and reference['fast']:
        if flags or max(deltas) <= -minimum:
            decision = 'investigate'
        elif min(deltas) >= minimum:
            decision = 'candidate'
    return dict(schema=1, decision=decision, warnings=flags, threshold_pct=minimum,
                medians=medians, median_pct=statistics.median(deltas), paired_pct=deltas)


def measure(args):
    if not 0 < args.minimum < 100:
        raise ValueError('Invalid threshold')
    apps = dict(A=args.reference, B=args.candidate)
    builds = {side: identity(app) for side, app in apps.items()}
    if any(builds['A'][key] != builds['B'][key] for key in ('mesa', 'runtime')):
        raise ValueError('Use the same locked Mesa build')
    RESULTS.mkdir(parents=True, exist_ok=True)
    out = Path(tempfile.mkdtemp(prefix='pair-', dir=RESULTS))
    print('Run ID', out.name, flush=True)
    host = machine()
    if host['thermal_state'] >= 2:
        raise RuntimeError('Serious thermal pressure before the first pair')
    work = dict(case='fill16-v1', scale=2, warmup=120, fields=args.fields, fast=args.fast,
                driver='kosmickrisp', cache='fresh-app', system_cache='uncontrolled', host=host,
                memory='import', allocator='lean', vsync=not args.fast, timeout_s=60,
                instrumentation='profile counters only', input_sha256=hashlib.sha256(video_test(fill=True)).hexdigest())
    rows = []
    options = dict(upscale=2, vsync=not args.fast)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        images = {}
        devices = {}
        for side, app in apps.items():
            folder = root / side
            check = run(app, initialize(folder), 'kosmickrisp', folder, fields=90, readback=True,
                        options=options, uncapped=args.fast)
            images[side] = signatures(check)
            devices[side] = check['gpu']
        if devices['A'] != devices['B']:
            raise RuntimeError('Mismatched GPU, cache or memory path')
        work['device'] = devices['A']
        divergence = first_divergence(images['A'], images['B'])
        (out / 'check.json').write_text(json.dumps(dict(divergence=divergence)))
        if divergence:
            raise RuntimeError(f'Different VI or final hashes at {divergence}. Timing cancelled.')
        work['image_id'] = hashlib.sha256(json.dumps(images['A'], sort_keys=True).encode()).hexdigest()
        plan = dict(schema=1, builds=builds, workload=work, pairs=args.pairs, threshold_pct=args.minimum,
                    order=['AB' if i % 2 == 0 else 'BA' for i in range(args.pairs)])
        (out / 'manifest.json').write_text(json.dumps(plan))
        with (out / 'rows.jsonl').open('x') as f:
            for pair in range(args.pairs):
                for side in ('AB' if pair % 2 == 0 else 'BA'):
                    folder = root / f'{side}-{pair}'
                    row = run(apps[side], initialize(folder), 'kosmickrisp', folder, fields=args.fields,
                              readback=False, warmup=120, options=options, uncapped=args.fast)
                    if (row['images'] or row['profile'] != [1, 0] or row['gpu'].split()[2] != 'import'
                            or row['allocator'] != 'lean' or row['driver'] != work['driver'] or row['gpu'] != work['device']):
                        raise RuntimeError('Unexpected readback or renderer configuration')
                    stats = summarize(row)
                    entry = dict(pair=pair, side=side, workload=work, diagnostic=False, verified=True,
                                 p99_ms=row['intervals_ms'][2], peak_mib=stats['footprint'][2],
                                 cpu_us_per_field=stats['cpu_us_per_field'])
                    for key in ['fields', 'scanouts', 'vi_per_s', 'over_25ms', 'over_50ms',
                                'audio_empty', 'intervals_ms', 'worst_ms']:
                        entry[key] = row[key]
                    rows.append(entry)
                    print(json.dumps(entry), file=f, flush=True)
    if machine() != host:
        raise RuntimeError('Host conditions changed between the start and end of the comparison')
    report = summarize_pairs(rows, args.minimum)
    (out / 'summary.json').write_text(json.dumps(report, indent=2))
    # Bencher Metric Format. No submission or credentials in the runner.
    bmf = {f'cartello/fill16/{side}': {k: {'value': v} for k, v in metrics.items()}
           for side, metrics in report['medians'].items()}
    (out / 'bencher.json').write_text(json.dumps(bmf, indent=2))
    print(json.dumps(report, indent=2))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--reference', required=True, type=Path)
    parser.add_argument('--candidate', default=APP, type=Path)
    parser.add_argument('--fast', action='store_true')
    parser.add_argument('--fields', default=600, type=int, choices=range(180, 7201), metavar='180..7200')
    parser.add_argument('--pairs', default=2, type=int, choices=range(1, 11))
    parser.add_argument('--minimum', default=3.0, type=float)
    measure(parser.parse_args())
