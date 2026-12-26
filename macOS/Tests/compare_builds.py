"""Alternate two profile players on generated programs. Speed only, never evidence of correct emulation.

The reference defaults to Cartello 1.0. Build it once with setup.py reference. Pass the same app twice to
measure the noise of this Mac.
"""
import argparse
import json
import math
from pathlib import Path
import plistlib
import statistics
import subprocess
import tempfile

from ares_reference import sha
from compare import candidate
from gameplay import signatures, summarize
from graphics import run
from profile_player import APP, ROOT
from qualification import initialize
from smoke import cached, cpu_video_test, video_test

RESULTS = ROOT / 'target/lab/results'
REFERENCE = ROOT / 'target/reference/v1.0.0/target/profile/Cartello.app'
METRICS = ('vi_per_s', 'cpu_us_per_field', 'p99_ms', 'peak_mib', 'over_25ms', 'over_50ms', 'audio_empty',
           'conflicts', 'conflict_us_per_field')


def idle_test():
    """Wait in the cached loop that an idle thread runs, a branch to itself with an empty delay slot."""
    return video_test(fill=True, after_vi=cached([0x1000ffff, 0]))


def readback_test():
    """Draw a filled frame, wait for the display processor, then read eight framebuffer lines. Repeat."""
    code = [
        0x3c08a410, 0x3c090020, 0x352a0030,  # DPC registers, start and end of the boot command list
        0x3c0ba430, 0x3c0da010, 0x240e0800,  # MI registers, framebuffer, clear-DP bit
    ]
    frame = len(code)
    code += [0xad6e0000, 0xad090000, 0xad0a0004]  # clear the interrupt, submit the list
    poll = len(code)
    code += [0x8d6f0008, 0, 0x31ef0020]    # MI_INTR, DP bit
    code += [0x11e00000 | ((poll - len(code) - 1) & 0xffff), 0]
    code += [0x8db00000 | line * 640 for line in range(8)]
    code += [0x10000000 | ((frame - len(code) - 1) & 0xffff), 0]
    return video_test(fill=True, after_vi=cached(code))


def audio_test():
    """Keep both AI buffers full with 1,024 stereo samples each at 44.1 kHz."""
    code = [
        0x3c08a450, 0x3c090010, 0x240b1000,  # AI registers, sample address, length in bytes
        0x240c044f, 0xad0c0010, 0x240c000f, 0xad0c0014, 0x240c0001, 0xad0c0008,  # DAC rate, bit rate, enable
    ]
    poll = len(code)
    code += [0x8d0a000c, 0]                # AI_STATUS, full flag in the sign bit
    code += [0x05400000 | ((poll - len(code) - 1) & 0xffff), 0]
    code += [0xad090000, 0xad0b0004]
    code += [0x10000000 | ((poll - len(code) - 1) & 0xffff), 0]
    return video_test(fill=True, after_vi=cached(code))


WORKLOADS = dict(idle=idle_test, cpu=cpu_video_test, readback=readback_test, audio=audio_test)


def machine():
    def output(*command):
        return subprocess.check_output(command, text=True, timeout=60).strip()
    session = output('xcrun', 'swift', '-e', '''
        import AppKit
        let p = ProcessInfo.processInfo
        print(p.thermalState.rawValue, p.isLowPowerModeEnabled, NSScreen.main?.maximumFramesPerSecond ?? 0)
    ''').split()
    return dict(chip=output('sysctl', '-n', 'machdep.cpu.brand_string'), os=output('sw_vers', '-productVersion'),
                power=output('pmset', '-g', 'batt').splitlines()[0], thermal=int(session[0]),
                low_power=session[1] == 'true', display_hz=int(session[2]))


def identity(app):
    """Bind a result to the exact core and runtime that ran."""
    if app == APP:
        candidate()
    contents = app / 'Contents'
    build = json.loads((contents / 'Resources/core.json').read_text())
    if build['variant'] != 'profile' or sha((contents / 'Frameworks/libcartello.dylib').read_bytes()) != build['binary']:
        raise ValueError(f'{app} is not an intact profile build')
    return dict(version=plistlib.loads((contents / 'Info.plist').read_bytes())['CFBundleShortVersionString'],
                source=build['source'], binary=build['binary'],
                player=sha((contents / 'MacOS/CartelloPlayer').read_bytes()),
                runtime=sha((contents / 'Resources/build.json').read_bytes()))


def summarize_pairs(rows, plan):
    """Compare neighbors. A verdict needs every pair to agree, a median beyond the threshold and separate ranges."""
    if plan.get('schema') != 1 or plan.get('kind') != 'paired':
        raise ValueError('Not a comparison from this runner')
    pairs, minimum = plan['pairs'], plan['minimum_pct']
    if len(rows) != 2 * pairs or not 1 <= pairs <= 20:
        raise ValueError('Incomplete comparison')
    for i, row in enumerate(rows):
        if (row['pair'], row['side']) != (i // 2, 'ABBA'[i % 4]) or row['workload'] != plan['workload']:
            raise ValueError('Rows are out of order or mixed')
        if row['fields'] != plan['fields'] or row['scanouts'] != plan['fields']:
            raise ValueError('Incomplete run')
        if any(not math.isfinite(row[k]) or row[k] < 0 for k in METRICS) or not row['vi_per_s'] or not row['cpu_us_per_field']:
            raise ValueError('Invalid metric')
    sides = {side: [row for row in rows if row['side'] == side] for side in 'AB'}
    medians = {side: {k: round(statistics.median(row[k] for row in group), 3) for k in METRICS}
               for side, group in sides.items()}
    # Paced runs are held to the display rate, so host CPU time shows the cost there.
    metric = 'vi_per_s' if plan['fast'] else 'cpu_us_per_field'
    faster = []
    for a, b in zip(sides['A'], sides['B'], strict=True):
        ratio = b[metric] / a[metric]
        faster.append(round(100 * ((ratio if plan['fast'] else 1 / ratio) - 1), 2))
    middle = statistics.median(faster)

    def separate(key):
        a, b = ([row[key] for row in sides[side]] for side in 'AB')
        return max(a) < min(b) or max(b) < min(a)

    # Five pairs can agree by chance. 1.0 once looked slower than itself while both sides covered the same range.
    agree = pairs >= 5 and abs(middle) >= minimum and (min(faster) > 0 or max(faster) < 0)
    verdict = 'no clear difference'
    if agree and separate(metric):
        verdict = 'faster' if middle > 0 else 'slower'
    warnings = [k for k in ('p99_ms', 'peak_mib') if medians['B'][k] > 1.05 * medians['A'][k]]
    # Host CPU time can rise in every pair while fields per second hide it in GPU or scheduling noise.
    cost = [b['cpu_us_per_field'] / a['cpu_us_per_field'] for a, b in zip(sides['A'], sides['B'], strict=True)]
    if pairs >= 5 and min(cost) > 1 and statistics.median(cost) >= 1 + minimum / 100 and separate('cpu_us_per_field'):
        warnings.append('cpu_us_per_field')
    if agree and not separate(metric):
        warnings.append('noisy')
    warnings += [k for k in ('over_25ms', 'over_50ms', 'audio_empty') if medians['B'][k] > medians['A'][k]]
    return dict(schema=1, workload=plan['workload'], fast=plan['fast'], pairs=pairs, metric=metric, verdict=verdict,
                candidate_speed_pct=dict(median=round(middle, 2), lowest=min(faster), highest=max(faster)),
                warnings=warnings, same_images=plan['same_images'], medians=dict(reference=medians['A'], candidate=medians['B']))


def measure(args, apps, builds, host, workload):
    out = Path(tempfile.mkdtemp(prefix='pair-', dir=RESULTS))
    image = WORKLOADS[workload]()
    options = dict(upscale=1, vsync=not args.fast)
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)

        def play(side, name, **extra):
            folder = root / name
            return run(apps[side], initialize(folder, image=image), 'kosmickrisp', folder, options=options,
                       uncapped=args.fast, **extra)

        # Timing changes between versions can move a frame to another field. Record it, don't hide it.
        checks = {side: play(side, 'check-' + side, fields=100) for side in 'AB'}
        images = {side: signatures(row) for side, row in checks.items()}
        plan = dict(schema=1, kind='paired', workload=workload, fast=args.fast, fields=args.fields, pairs=args.pairs,
                    minimum_pct=args.minimum, image_sha256=sha(bytes(image)), host=host,
                    builds=dict(reference=builds['A'], candidate=builds['B']),
                    same_images=images['A'] == images['B'],
                    distinct_images={side: len({frame[4] for frame in images[side]['vi']}) for side in 'AB'})
        (out / 'manifest.json').write_text(json.dumps(plan))
        rows = []
        with (out / 'rows.jsonl').open('x') as stream:
            for i in range(2 * args.pairs):
                side = 'ABBA'[i % 4]
                row = play(side, str(i), fields=args.fields, warmup=120, readback=False)
                if (row['images'] or row['profile'] != [1, 0] or row['allocator'] != 'lean'
                        or row['gpu'] != checks['A']['gpu'] or row['gpu'] != checks['B']['gpu']):
                    raise RuntimeError('Unexpected player configuration')
                stats = summarize(row)
                entry = dict(pair=i // 2, side=side, workload=workload, p99_ms=row['intervals_ms'][2],
                             peak_mib=stats['footprint'][2], cpu_us_per_field=stats['cpu_us_per_field'],
                             conflicts=stats['conflicts'], conflict_us_per_field=stats['conflict_us_per_field'])
                entry |= {k: row[k] for k in ('fields', 'scanouts', 'vi_per_s', 'over_25ms', 'over_50ms', 'audio_empty')}
                rows.append(entry)
                print(json.dumps(entry), file=stream, flush=True)
    report = summarize_pairs(rows, plan)
    (out / 'summary.json').write_text(json.dumps(report, indent=2))
    a, b, speed = *report['medians'].values(), report['candidate_speed_pct']
    print(f"{workload:<9} {report['verdict']:<20} {speed['median']:+7.1f}% ({speed['lowest']:+.1f} to {speed['highest']:+.1f})"
          f"  fields/s {a['vi_per_s']:.0f} -> {b['vi_per_s']:.0f}  CPU us/field {a['cpu_us_per_field']:.0f} -> "
          f"{b['cpu_us_per_field']:.0f}  {'same' if plan['same_images'] else 'different'} images  {out.name}"
          + (f"  check {', '.join(report['warnings'])}" if report['warnings'] else ''), flush=True)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument('--reference', type=Path, default=REFERENCE)
    parser.add_argument('--candidate', type=Path, default=APP)
    parser.add_argument('--workload', choices=[*WORKLOADS, 'all'], default='all')
    parser.add_argument('--fast', action='store_true', help='measure throughput without pacing')
    parser.add_argument('--fields', default=900, type=int, choices=range(180, 7201), metavar='180..7200')
    parser.add_argument('--pairs', default=5, type=int, choices=range(1, 21), metavar='1..20')
    parser.add_argument('--minimum', default=3.0, type=float, help='smallest median change to call, in percent')
    args = parser.parse_args()
    apps = dict(A=args.reference.absolute(), B=args.candidate.absolute())
    if not apps['A'].is_dir():
        raise SystemExit('Build the reference first with python3 -B macOS/Tools/setup.py reference')
    builds = {side: identity(app) for side, app in apps.items()}
    if builds['A']['runtime'] != builds['B']['runtime']:
        raise SystemExit('The builds use different graphics runtimes')
    host = machine()
    if host['thermal'] or host['low_power']:
        raise SystemExit('The Mac is hot or in Low Power Mode. Measure later.')
    RESULTS.mkdir(parents=True, exist_ok=True)
    print(f"Reference {builds['A']['version']} {builds['A']['source'][:12]}, candidate {builds['B']['version']} "
          f"{builds['B']['source'][:12]}, {'uncapped' if args.fast else 'paced'}", flush=True)
    for workload in WORKLOADS if args.workload == 'all' else [args.workload]:
        measure(args, apps, builds, host, workload)
    if machine() != host:
        raise SystemExit('Power, heat or display changed during the comparison. Discard these results.')


if __name__ == '__main__':
    main()
