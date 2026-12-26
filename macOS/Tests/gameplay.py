"""Reproducible single-player test input for a local profiling build."""
from pathlib import Path
import argparse
import csv
import json
import statistics
import struct
import tempfile

from graphics import run
from smoke import video_test

APP = Path(__file__).resolve().parents[2] / "target/profile/Cartello.app"
# See PadState.packed in macOS/Shared/Controls.swift.
RIGHT, LEFT, DOWN, START, Z, B, A = 1, 2, 4, 16, 32, 64, 128
C_RIGHT, C_LEFT, C_DOWN, C_UP = 256, 512, 1024, 2048
SCENES = ("none", "race", "golden", "indy", "killer")


def stick(x=0, y=0):
    return (x & 255) << 16 | (y & 255) << 24


def controller(scene, length):
    def at(i):
        if scene == 'none':
            return 0
        if i < 800:
            return START if i % 160 < 8 else 0
        if scene == 'race':
            if 1020 <= i < 1030:
                return DOWN
            if i >= 2400:
                return A | stick(5 if i % 300 < 140 else -6)
        if scene == 'killer':
            if i < 2220:
                return START if i % 220 < 15 else (A if i % 110 < 12 else 0)
            attacks = (A, B, Z, C_RIGHT, C_LEFT, C_DOWN, C_UP, 0)
            return (RIGHT if i % 240 < 160 else LEFT) | attacks[(i // 6) % 8]
        if scene == 'golden' and i >= 2400:
            t = (i - 2400) % 720
            x = 0 if t < 120 else 24 if t < 240 else -28 if t < 480 else 16
            return stick(x, 65 if t < 520 else -36) | (Z if t % 28 < 10 else 0) | (B if t % 360 < 7 else 0)
        if scene == 'indy' and i >= 6060:
            t = (i - 6060) % 480
            return stick(42 if 100 < t < 180 else -18, 66 if t < 340 else -50) | (A if t % 100 < 9 else 0)
        return A if i % 80 < 8 else 0
    return [at(i) for i in range(length)]


def write_trace(root, scene, length, offset=0):
    data = controller(scene, length + offset)[offset:]
    (root / 'pad.bin').write_bytes(struct.pack(f'<{len(data)}I', *data))


def summarize(record):
    start = record['warmup']
    end = start + record['requested_fields']
    # Include the closing boundary when the helper reports it before seeing EOF.
    samples = [s for s in record['samples'] if start <= s['field'] <= end]
    if len(samples) < 2:
        raise RuntimeError("Profiling samples unavailable")
    first, last = samples[0], samples[-1]
    mib = 1024**2
    stats = {}
    for key in ('footprint', 'rss', 'tracked'):
        values = [s[key]/mib for s in samples]
        stats[key] = [round(x, 2) for x in (values[0], statistics.median(values), max(values), values[-1])]
    delta = last['field'] - first['field']
    stats['sample_fields'] = delta
    for key in ('cpu_us', 'triangles', 'rectangles'):
        stats[key+'_per_field'] = round((last[key]-first[key])/delta, 2)
    if 'allocations' in first:
        stats['allocations'] = last['allocations'] - first['allocations']
        stats['allocated_mib'] = round((last['allocated_bytes']-first['allocated_bytes'])/mib, 2)
    if 'conflicts' in first:
        stats['conflicts'] = last['conflicts'] - first['conflicts']
        for key in ('conflict', 'render', 'present'):
            elapsed_ns = last[key+'_ns'] - first[key+'_ns']
            stats[key+'_us_per_field'] = round(elapsed_ns/(1000*delta), 2)
    return stats


def cadence(path, row):
    """Count VI origin changes separately from the number of scanned fields."""
    start = row['warmup']
    end = start + row['requested_fields']
    changes = []
    with path.open(newline='') as f:
        reader = csv.reader(f)
        if next(reader, None) != ['field', 'origin_changes']:
            raise ValueError('Unexpected video cadence trace')
        for expected, values in enumerate(reader):
            field, count = map(int, values)
            if field != expected or count < 0:
                raise ValueError('Invalid video cadence sample')
            if start <= field < end:
                changes.append(count)
    if not changes or len(changes) != row['requested_fields']:
        raise ValueError('Incomplete video cadence trace')
    return dict(origin_changes=sum(changes), repeated_fields=changes.count(0),
                multiple_changes=sum(c > 1 for c in changes),
                per_60_fields=[sum(changes[i:i+60]) for i in range(0, len(changes)-59, 60)])


def signatures(row):
    start = row['warmup']
    end = start + row['requested_fields']
    images = {}
    for stage in ('vi', 'final'):
        selected = [frame for frame in row['images'].get(stage, []) if start <= frame[0] < end]
        if not selected or not any(frame[3] for frame in selected):
            raise RuntimeError(f"No nonblack {stage} image within the measured window")
        images[stage] = selected
    return images


def audio_events(path, row):
    """Explain every empty observation without filtering starts or skipped fields."""
    events = []
    previous = None
    count = 0
    with path.open(newline='') as stream:
        reader = csv.DictReader(stream)
        if reader.fieldnames != ['field', 'time_us', 'hz', 'in_frames', 'queued_frames',
                                  'available_bytes', 'pad_frames', 'output_period_us']:
            raise ValueError('Unexpected audio trace header')
        for count, data in enumerate(reader, 1):
            item = {key: int(value) for key, value in data.items()}
            if (min(item.values()) < 0 or not item['hz'] or not item['in_frames']
                    or previous and (item['field'] < previous['field'] or item['time_us'] < previous['time_us'])):
                raise ValueError('Invalid audio trace observation')
            if not item['available_bytes']:
                events.append(dict(field=item['field'], submission=count,
                                   fields_without_submission=None if previous is None else
                                   max(0, item['field'] - previous['field'] - 1),
                                   interval_us=None if previous is None else item['time_us'] - previous['time_us'],
                                   output_period_us=item['output_period_us'],
                                   padding_us=round(item['pad_frames'] * 1_000_000 / item['hz'])))
            previous = item
    stats = row['audio_queue']
    if (not stats or count != stats['submissions'] or len(events) != row['audio_empty']
            or len(events) != stats['initial_empty'] + stats['later_empty']):
        raise ValueError('Audio trace and player counters disagree')
    return events


def experiment(args):
    from compare import candidate
    build = candidate()
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        game = args.game
        if game is None:
            game = base/'fixture.z64'
            game.write_bytes(video_test(fill=True))
        total = args.skip + args.fields
        with args.output.open('x') as output:
            for cycle in range(args.repeat):
                driver = "kosmickrisp"
                extra = dict(CARTELLO_PROFILE_STRIDE=str(args.sample_every))
                if args.cadence:
                    extra["CARTELLO_TEST_CADENCE"] = "1"
                if args.audio_trace:
                    extra["CARTELLO_TEST_AUDIO_TRACE"] = "1"
                if args.trace:
                    extra["CARTELLO_PROFILE_TRACE"] = "1"
                root = base/str(cycle)
                root.mkdir()
                (root/'.cartello-test').touch()
                if args.reuse_cache:
                    cache = base / 'cache'
                    cache.mkdir(exist_ok=True)
                    (root / 'cache').symlink_to(cache, target_is_directory=True)
                write_trace(root, args.scene, total + 12)
                print(args.scene, cycle, flush=True)
                row = run(args.app, game, driver, root, args.fields, args.check, extra,
                          {'upscale': args.scale, 'vsync': not args.fast}, args.skip,
                          uncapped=args.fast, timeout=60 + total/15)
                actual = [int(extra.get('CARTELLO_PROFILE_LEAN', driver == 'kosmickrisp')),
                          int(extra.get('CARTELLO_PROFILE_POOL', 0))]
                if row['profile'] != actual:
                    raise RuntimeError("Use a matching profiling build")
                if candidate() != build:
                    raise ValueError('Build changed during measurement')
                row.update(scene=args.scene, run=cycle+1, candidate=build, kind='diagnostic')
                if args.audio_trace:
                    row['diagnostic'] = True
                    row['audio_events'] = audio_events(root / 'audio-queue.csv', row)
                    print('Empty queue observations:', len(row['audio_events']), flush=True)
                if args.cadence:
                    row['diagnostic'] = True
                    row['cadence'] = cadence(root / 'cadence.csv', row)
                    print('VI origin changes:', row['cadence']['origin_changes'], flush=True)
                row.update(summarize(row))
                print(json.dumps(row), file=output, flush=True)
                if args.check:
                    print("Image samples", {k: len(v) for k, v in signatures(row).items()})
                print(row['vi_per_s'], row['intervals_ms'], row['footprint'], row['tracked'],
                      row['triangles_per_field'], row['cpu_us_per_field'], flush=True)
if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.set_defaults(app=APP)
    parser.add_argument('--game', type=Path)
    parser.add_argument('--scene', choices=SCENES, default='none')
    parser.add_argument('--skip', type=int, default=120)
    parser.add_argument('--fields', type=int, default=600)
    parser.add_argument('--repeat', type=int, default=1)
    parser.add_argument('--scale', type=int, choices=(1, 2, 4, 8), default=2)
    parser.add_argument('--fast', action='store_true')
    parser.add_argument('--check', action='store_true')
    parser.add_argument('--cadence', action='store_true',
                        help='Record guest framebuffer switches per field in a separate diagnostic run')
    parser.add_argument('--audio-trace', action='store_true',
                        help='Include submission intervals and missing fields for each empty audio queue')
    parser.add_argument('--trace', action='store_true', help='Trace slow Vulkan calls in the profile build')
    parser.add_argument('--reuse-cache', action='store_true', help='Reuse the candidate pipeline cache across cycles')
    parser.add_argument('--sample-every', type=int, default=120)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    if args.cadence and (args.check or args.trace or args.audio_trace):
        parser.error('Use --cadence separately from image checks and other diagnostics')
    if args.audio_trace and (args.fast or args.check):
        parser.error("Use --audio-trace with paced playback and no image readback")
    if args.scene != 'none' and not args.game:
        parser.error("Select a local cartridge with --game for controller playback")
    if args.fields < 120 or args.skip < 0 or args.repeat < 1 or args.sample_every < 1:
        parser.error('Invalid measurement interval')
    experiment(args)
