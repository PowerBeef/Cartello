"""One bounded synthetic profiling session. No commercial input or library process."""
import argparse
import json
import math
from pathlib import Path
import subprocess
import tempfile

from graphics import run
from qualification import initialize

ROOT = Path(__file__).resolve().parents[2]
APP = ROOT / 'target/profile/Cartello.app'
TRACES = ROOT / 'target/lab/traces'
TEMPLATES = {'cpu': 'CPU Profiler', 'time': 'Time Profiler', 'memory': 'Game Memory',
             'metal': 'Metal System Trace', 'game': 'Game Performance Overview',
             'counters': 'CPU Counters', 'allocations': 'Allocations', 'system': 'System Trace'}


def uuid(path):
    return subprocess.check_output(['xcrun', 'dwarfdump', '--uuid', path], text=True).split()[1]


def symbols():
    result = {}
    for name in ['MacOS/CartelloPlayer', 'Frameworks/libcartello.dylib']:
        key = uuid(APP / 'Contents' / name)
        if uuid(APP.parent / 'Symbols' / (key + '.dSYM')) != key:
            raise ValueError(f'Mismatched symbols for {name}')
        result[name] = key
    return result


def intervals(log):
    stats = {}
    for line in log.splitlines():
        if not line.startswith('CARTELLO_TIMER_V1 '):
            continue
        _, first, end, tag, call, frame, count = line.split()
        values = list(map(float, (call, frame, count)))
        if (tag in stats or int(end) <= int(first)
                or not all(math.isfinite(x) and x >= 0 for x in values)):
            raise ValueError('Invalid GPU timing report')
        stats[tag] = dict(first=int(first), end=int(end), us_per_call=values[0],
                          us_per_context=values[1], calls_per_context=values[2])
    if len({(v['first'], v['end']) for v in stats.values()}) > 1:
        raise ValueError('Mixed timer windows')
    if not any(t['us_per_call'] > 0 for t in stats.values()):
        raise ValueError('No nonzero timestamp samples')
    return stats


def capture(mode, output):
    identities = symbols()
    trace = output / 'player.trace'
    recorder = None
    extra = {}
    timed = mode.startswith('timers-')
    if timed:
        extra.update(CARTELLO_GPU_TIMERS=mode[-1], CARTELLO_TIMER_SKIP='60')
    if mode == 'calls':
        extra.update(CARTELLO_PROFILE_TRACE='1')
    if mode in TEMPLATES:
        extra.update(CARTELLO_SIGNPOSTS='1')

    def attach(pid):
        nonlocal recorder
        if mode in TEMPLATES:
            recorder = subprocess.Popen(['xcrun', 'xctrace', 'record', '--template', TEMPLATES[mode],
                                         '--attach', str(pid), '--time-limit', '4s', '--output', trace])

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        game = initialize(root)
        try:
            row = run(APP, game, 'kosmickrisp', root, fields=600 if mode in TEMPLATES else 240,
                      warmup=60, readback=False, on_ready=attach, extra=extra, timeout=50,
                      options={'vsync': mode in TEMPLATES}, uncapped=mode not in TEMPLATES)
            if not row['profile'] or not row['scanouts']:
                raise RuntimeError('Missing profiling hooks or empty fixture')
            if recorder:
                if recorder.wait(timeout=35) != 0 or not trace.is_dir():
                    raise RuntimeError('Instruments failed to attach to the helper')
                with (output / 'tracks.txt').open('x') as file:
                    subprocess.run(['xcrun', 'xctrace', 'toc', trace], stdout=file, check=True, timeout=30)
            timing = intervals((root / 'player.log').read_text(errors='replace')) if timed else {}
        finally:
            if recorder and recorder.poll() is None:
                recorder.terminate()
                try:
                    recorder.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    recorder.kill()
                    recorder.wait()
    summary = dict(schema=1, diagnostic=True, mode=mode, uuids=identities,
                   timers=timing, row=row)
    (output / 'diagnostic.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(output.name, mode, row['vi_per_s'], 'diagnostic VI/s', sorted(timing))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=['control', 'timers-1', 'timers-2', 'calls', *TEMPLATES])
    args = parser.parse_args()
    TRACES.mkdir(parents=True, exist_ok=True)
    capture(args.mode, Path(tempfile.mkdtemp(prefix=args.mode + '-', dir=TRACES)))
