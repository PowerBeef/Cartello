"""Cold-boot comparisons against pinned ares only. Never accepts a captured emulator baseline."""
import argparse
from itertools import zip_longest
import json
from pathlib import Path
import re
import struct
import subprocess
import sys
import tempfile

from ares_reference import ROOT, REV, reference, sha
from graphics import run
from smoke import video_test
from profile_player import APP

sys.path.insert(0, str(ROOT / 'macOS/Dependencies'))
from package import core_record

STRIDE = 30
RUNS = 3


OPTIONS = dict(cpu='interpreter', rsp='interpreter', expansion='per-case',
               accessory='port-1-controller-pak-32KiB', boot='cold', saves='fresh',
               vi=True, weave=False, supersampling=False, upscale=1, clock='standard')


def candidate():
    bundle = APP / 'Contents'
    if APP.resolve() != APP or (bundle / 'MacOS/CartelloPlayer').is_symlink():
        raise ValueError('Linked candidate')
    actual = core_record(bundle, 'profile')
    if actual != json.loads((bundle / 'Resources/core.json').read_text()):
        raise ValueError('Stale player. Build the current profile first.')
    subprocess.run(['codesign', '--verify', '--deep', '--strict', APP], check=True)
    return dict(actual, player=sha((bundle / 'MacOS/CartelloPlayer').read_bytes()))


def parse(lines, pad, region, memory, *, source, private_scanout=False):
    fields = len(pad) // 4
    if len(pad) % 4 or fields < 2 or source not in ('ares', 'candidate'):
        raise ValueError('Bad trace identity')
    rows, images, polls, done = [], {}, 0, False
    for parts in (line.split() for line in lines):
        if not parts or done:
            raise ValueError('Unexpected data outside run')
        tag = parts[0]
        if tag == 'V':
            _, field, origin, width, depth, serrate, samples, digest = parts
            if int(field) != len(rows) or len(rows) >= fields:
                raise ValueError('Out-of-order or duplicate VI')
            regs = tuple(map(int, (origin, width, depth, serrate)))
            if any(x < 0 or x >= limit for x, limit in zip(regs, (1 << 24, 4096, 4, 2))):
                raise ValueError('Malformed VI registers')
            count = int(samples)
            if (not 0 <= count <= 1_000_000 or not re.fullmatch('[0-9a-f]{16}', digest)
                    or (not count and int(digest, 16))):
                raise ValueError('Invalid guest audio record')
            rows.append(dict(vi=regs, polls=polls, ai=(count, digest)))
        elif tag == 'P':
            _, field, ordinal, word = parts
            polls += 1
            if (int(field) != len(rows) or len(rows) >= fields or int(ordinal) != polls
                    or not re.fullmatch('[0-9a-f]{8}', word)
                    or int(word, 16) != struct.unpack_from('<I', pad, 4 * len(rows))[0]):
                raise ValueError('Controller sample does not match the scheduled bytes')
        elif tag == 'B' and private_scanout:
            _, field = parts
            field = int(field)
            if field % STRIDE or field in images or not 0 <= field < fields:
                raise ValueError('Malformed inactive VI window')
            images[field] = None
        elif tag == 'R':
            _, field, data = parts
            field = int(field)
            if field % STRIDE or field in images or not 0 <= field < fields or not re.fullmatch('[0-9a-f]{288}', data):
                raise ValueError('Malformed VI image sample')
            images[field] = data
        elif tag == 'OK' and source == 'ares':
            _, count, consumed, tv, size, lit = parts
            if (int(count), int(consumed), tv, int(size)) != (fields, polls, region, memory) or int(lit) < 1:
                raise ValueError('Missing renderer output or wrong machine')
            done = True
        else:
            raise ValueError('Unrecognized trace event')
    if len(rows) != fields or (source == 'ares' and not done):
        raise ValueError('Incomplete trace')
    # The boot field may not have an image. All later scheduled samples are mandatory.
    for field in range(STRIDE, fields, STRIDE):
        if field not in images:
            raise ValueError(f'Missing image at VI {field}')
        if images[field] is None:
            rows[field]['blank'] = True
        else:
            rows[field]['rgb'] = images[field]
    if not any(any(bytes.fromhex(r.get('rgb', ''))) for r in rows):
        raise ValueError('No visible scanout at a sampled field')
    return rows


def active_start(lines):
    # Cartello issues synthetic screen callbacks while VI is disabled at boot.
    # ares counts only active VI. Never discard a poll or a later blank field.
    for i, line in enumerate(lines):
        tag, field, _, _, depth, _, count, digest = line.split()
        if tag != 'V' or int(field) != i:
            raise ValueError('Poll or event before the first active VI')
        if int(depth):
            return i
        if int(count) or int(digest, 16):
            raise ValueError('Audio before active VI')
    raise ValueError('VI did not become active in the boot window')


def boot_fields(rom, pad, memory):
    with tempfile.TemporaryDirectory(prefix='cartello-boot-') as name:
        root = Path(name)
        (root / '.cartello-test').touch()
        game = root / 'test.z64'
        game.write_bytes(rom)
        (root / 'pad.bin').write_bytes(pad[:4] * 120)
        extra = {'CARTELLO_TEST_BEHAVIOR': '120'}
        if memory == 4:
            extra['CARTELLO_TEST_4MB'] = '1'
        run(APP, game, 'kosmickrisp', root, 120, False, extra, dict(upscale=1, vsync=False), uncapped=True)
        return active_start((root / 'behavior.txt').read_text().splitlines())


def capture(source, rom, pad, region, memory, tools, inactive=0):
    with tempfile.TemporaryDirectory(prefix='cartello-case-') as name:
        root = Path(name)
        game = root / 'test.z64'
        game.write_bytes(rom)
        (root / 'pad.bin').write_bytes(pad)
        fields = len(pad) // 4
        if source == 'ares':
            exe, driver, _ = tools
            result = subprocess.run([exe, game, root / 'pad.bin', str(memory)], cwd=root,
                                    env=dict(HOME=name, TMPDIR=name, PATH='/usr/bin:/bin',
                                             GRANITE_VULKAN_LIBRARY=str(driver)),
                                    capture_output=True, check=True, timeout=90 + fields / 2)
            if b'invalid IPL2 checksum' in result.stdout + result.stderr:
                raise ValueError('ares rejected cartridge boot')
            if b'Vulkan Enabled: using paraLLEl-RDP' not in result.stderr or b'No RDP rendering' in result.stderr:
                raise ValueError('ares renderer not verified')
            lines = [s for s in result.stdout.decode(errors='replace').splitlines()
                     if s.startswith(('V ', 'P ', 'R ', 'OK '))]
        elif source == 'candidate':
            (root / '.cartello-test').touch()
            images = []
            (root / 'pad.bin').write_bytes(pad[:4] * inactive + pad)
            total = fields + inactive
            extra = dict(CARTELLO_PROFILE_STRIDE='1', CARTELLO_PROFILE_REGIONS='1',
                         CARTELLO_TEST_BEHAVIOR=str(total))
            if memory == 4:
                extra['CARTELLO_TEST_4MB'] = '1'
            record = run(APP, game, 'kosmickrisp', root, total, True, extra, dict(upscale=1, vsync=False),
                         uncapped=True, timeout=90 + fields / 10,
                         on_regions=lambda i, b: images.append(f'R {i-inactive} {b.hex()}')
                         if inactive <= i < total and (i-inactive) % STRIDE == 0 else None)
            if record['profile'] != [1, 0] or record['fields'] != total or record['load_count']:
                raise ValueError('Unexpected profile, checkpoint or field count')
            raw = (root / 'behavior.txt').read_text().splitlines()
            if active_start(raw) != inactive:
                raise ValueError('Inconsistent startup transition')
            lines = []
            for event in raw[inactive:]:
                tag, clock, rest = event.split(' ', 2)
                lines.append(f'{tag} {int(clock)-inactive} {rest}')
            lines.extend(images)
        else:
            raise ValueError('Unknown participant')
        return parse(lines, pad, region, memory, source=source)


def difference(left, right):
    for field, (a, b) in enumerate(zip_longest(left, right)):
        if a is None or b is None:
            return dict(field=field, stage='length')
        for stage in ('polls', 'vi', 'ai', 'blank', 'rgb'):
            if a.get(stage) != b.get(stage):
                result = dict(stage=stage, field=field)
                if stage == 'rgb' and stage in a and stage in b:
                    delta = [abs(x-y) for x,y in zip(bytes.fromhex(a[stage]), bytes.fromhex(b[stage]), strict=True)]
                    result.update(max_channel_error=max(delta), first_channel=next(i for i,d in enumerate(delta) if d))
                elif stage in ('polls', 'vi', 'ai'):
                    result.update(expected=a[stage], actual=b[stage])
                return result


def assess(runs, *, interactive):
    if set(runs) != {'ares', 'candidate'} or any(len(v) != RUNS for v in runs.values()):
        raise ValueError('Three cold boots per participant required')
    for source, samples in runs.items():
        if not samples[0] or any(difference(samples[0], s) for s in samples[1:]):
            return dict(status='blocked', reason='Nonrepeatable or empty ' + source)
    expected, actual = runs['ares'][0], runs['candidate'][0]
    if interactive and not expected[-1]['polls']:
        return dict(status='blocked', reason='No reference controller polls')
    delta = difference(expected, actual)
    return dict(status='diverged' if delta else 'pass', divergence=delta, polls=expected[-1]['polls'])


def compare(rom, pad, memory, *, synthetic, evidence=None):
    if memory not in (4, 8) or not 61 <= len(pad)//4 <= 107880 or len(pad)%4 or not 4096 <= len(rom) <= 64*1024*1024:
        raise ValueError('Expected 61–107880 complete inputs and a valid cartridge size')
    if rom[:4] != bytes.fromhex('80371240') or rom[59:62] == b'NCT':
        raise ValueError('Expected big-endian image supporting a Controller Pak')
    country = chr(rom[62])
    if country not in 'ACDEFIJKNPSUWXY':
        raise ValueError('Region unsupported by this comparison')
    region = 'PAL' if country in 'DFIPSUWXY' else 'NTSC'
    tools = reference()
    build = candidate()
    receipt = tools[2]
    if receipt['revision'] != REV:
        raise ValueError('Unreviewed emulator revision')
    report = dict(schema=2, scope='VI registers, SI polls, active AI word counts and checksums, 8x6 RGB means every 30 fields',
                  reference='ares', revision=REV, adapter=receipt['adapter'], binary=receipt['binary'],
                  renderer=receipt['renderer'], compiler=receipt['compiler'], settings=OPTIONS,
                  rom_revision=rom[63], country=country, boot_code=sha(rom[64:4096]),
                  runner=sha(Path(__file__).read_bytes()),
                  candidate=build, region=region, memory=memory, fields=len(pad)//4, boots=RUNS,
                  case=sha(rom), script=sha(pad), synthetic=synthetic, runs={})
    inactive = boot_fields(rom, pad, memory)
    report['initial_disabled_vi_callbacks'] = inactive
    runs = {}
    for source in ('ares', 'candidate'):
        samples = []
        for _ in range(RUNS):
            samples.append(capture(source, rom, pad, region, memory, tools, inactive))
        runs[source] = samples
        report['runs'][source] = [sha(json.dumps(s, sort_keys=True).encode()) for s in samples]
        # Retain the canonical observations locally for deterministic mismatches.
        # These files are evidence only. No runner accepts them as inputs.
        if evidence is not None:
            for i, sample in enumerate(samples):
                if i == 0 or difference(samples[0], sample):
                    path = evidence / f'{source}-{i}.json'
                    with path.open('x') as output:
                        json.dump(sample, output, sort_keys=True)
    if candidate() != build or reference()[2] != receipt:
        raise ValueError('Build changed during capture')
    report.update(assess(runs, interactive=not synthetic or any(pad)))
    if report.get('divergence') is not None:
        report['last_agreed_field'] = report['divergence']['field'] - 1
        if report['divergence']['field'] == 0:
            report['last_agreed_field'] = None
    report['ai_words'] = sum(row['ai'][0] for row in runs['ares'][0])
    if synthetic and any(pad):
        # Two known stereo words every active field after SI initialization.
        expected = (0x0123fedc * 1099511628211 ^ 0x456789ab) & ((1 << 64)-1)
        for index, row in enumerate(runs['ares'][0]):
            origin = 0x140000 if pad[index*4] & 128 else 0x100000
            if (row['vi'] != (origin, 320, 2, 0) or row['polls'] != index or
                    row['ai'] != ((2, f'{expected:016x}') if index else (0, '0'*16))):
                return report | dict(status='blocked', reason=f'Incorrect reference VI/SI/AI pattern at {index}')
        blue, mixed = (bytes.fromhex(runs['ares'][0][i]['rgb']) for i in (30, 60))
        if (max(blue[0::3] + blue[1::3]) or min(blue[2::3]) < 128
                or max(mixed[2::3]) or min(mixed[0::3] + mixed[1::3]) < 64):
            return report | dict(status='blocked', reason='Reference surface transition missing')
    if not synthetic and report['status'] == 'pass':
        # Never certify game behavior from a matching prefix or a blank title screen.
        report.update(status='blocked', observations='pass',
                      reason='Scene anchors, boot state and persistent data still need verification')
    return report


def check_images(path):
    seen = set()
    for line in path.read_text().splitlines():
        row = json.loads(line)
        key = row['case'], row['run']
        if key in seen or row.get('error') or row['driver'] != 'kosmickrisp' or row['fields'] != row['requested_fields']:
            raise ValueError('Duplicate, unknown or incomplete candidate')
        seen.add(key)
        if row['fields'] < 60 or row['warmup'] < 0 or row.get('failed_loads') or row.get('load_count'):
            raise ValueError('Incomplete screen probe')
        for stage in ('vi', 'final'):
            start = row['warmup']
            images = [sample for sample in row['images'][stage] if start <= sample[0] < start + row['fields']]
            expected = set(range(max(30, ((start+29)//30)*30), start+row['fields'], 30))
            observed = {i[0] for i in images}
            if not expected <= observed or not any(i[3] for i in images) or len(observed) != len(images):
                raise ValueError('Missing visible or duplicate candidate image')
    if not seen:
        raise ValueError('No records')
    print('Candidate image checks passed', len(seen))


def cartridge(image):
    """Package our original guest with the same open-source boot tool as nemu64-test."""
    payload = image[0x40:0x1000]
    address = 0x80000400
    # One executable ELF32 MIPS segment. The guest contains no relocations.
    header = struct.pack('>16sHHIIIIIHHHHHH', b'\x7fELF\x01\x02\x01', 2, 8, 1, address,
                         52, 0, 0x20000000, 52, 32, 1, 0, 0, 0)
    program = struct.pack('>8I', 1, 256, address, address, len(payload), len(payload), 5, 16)
    tool = ROOT / 'target/lab/toolchain/cargo/bin/nust64'
    with tempfile.TemporaryDirectory() as directory:
        elf = Path(directory) / 'probe.elf'
        elf.write_bytes((header + program).ljust(256, b'\0') + payload)
        subprocess.run([tool, '--name', 'CARTELLO VIDEO TEST', '--elf', elf],
                       check=True, capture_output=True, timeout=20)
        data = bytearray(elf.with_suffix('.z64').read_bytes())
        data[59:63] = image[59:63]
        return data


def controller_test(*, after_blue=(), per_poll=(), poll_line=256):
    """Original guest. Wait for a field wrap, then request one SI reply per field."""
    program = []
    if poll_line not in (8, 256):
        raise ValueError("Unsupported control phase")

    def wait(current_high, line=256):
        # Use the same comparison for crossing the threshold and wrapping.
        program.extend([0x8d0c0010, 0, 0x2d8c0000 | line, 0x1580fffc if current_high else 0x1180fffc, 0])

    wait(True)
    wait(False)
    # 64-byte PIF command at physical 0x190000. Read port 1, then terminate.
    program.extend([0x3c09a019, 0x3c0a0104, 0x354a0100, 0xad2a0000,
                    0x340a00fe, 0xad2a0004, 0x340a0001, 0xad2a003c,
                    0x3c0ba480, 0x3c0d0019, 0x3c0e1fc0, 0x35ce07c0])
    def dma(reg):
        program.extend([0xad6d0000, 0xad6e0000 | reg, 0x8d6c0018, 0,
                        0x318c0003, 0x1580fffc, 0, 0xad600018])
    dma(16)
    # Two distinct stereo words in uncached RAM at 0x1a0000. Enable AI,
    # select a nominal 32 kHz clock and consume one aligned beat per field.
    program.extend([0x3c0fa01a, 0x3c0a0123, 0x354afedc, 0xadea0000,
                    0x3c0a4567, 0x354a89ab, 0xadea0004, 0x3c0fa450,
                    0x340a05f0, 0xadea0010, 0x340a000f, 0xadea0014,
                    0x340a0001, 0xadea0008])
    loop = len(program)
    wait(True, poll_line)
    dma(4)
    program.extend(per_poll)
    program.extend([0xade0000c, 0x3c0a001a, 0xadea0000, 0x340a0008, 0xadea0004])
    # Map A to framebuffer origin. An incorrect button byte also changes VI output.
    program.extend([0x912a0003, 0, 0x314a0080, 0x000a52c0, 0x3c0c0010,
                    0x018a6025, 0xad0c0004])
    wait(False, poll_line)
    program.extend([0x10000000 | ((loop-len(program)-1) & 0xffff), 0])
    # A selects a separate blue 320 x 240 RGBA5551 surface. Prepare it
    # before enabling VI. The red/green surface is produced solely by DP.
    blue = [0x3c09a014, 0x3c0aa016, 0x354a5800, 0x3c0b003f, 0x356b003f,
            0xad2b0000, 0x25290004, 0x152afffd, 0]
    return video_test(fill=True, before_vi=[*blue, *after_blue], after_vi=program, enable_last=bool(after_blue))


def poll_script(fields):
    return b''.join(struct.pack('<I', (0x80 if (i // 24) % 2 else 0) | 0x0afd0000)
                    for i in range(fields))


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    sub = parser.add_subparsers(dest='mode', required=True)
    sub.add_parser('check-images').add_argument('path', type=Path)
    probe = sub.add_parser('synthetic')
    probe.add_argument('--controller', action='store_true')
    probe.add_argument('--fields', type=int, default=90)
    game = sub.add_parser('game')
    game.add_argument('rom', type=Path)
    game.add_argument('inputs', type=Path)
    for branch in (game, probe):
        branch.add_argument('--memory', type=int, choices=(4, 8), default=8)
    args = parser.parse_args()
    if args.mode == 'check-images':
        return check_images(args.path)
    lab = ROOT / 'target/lab/behavior'
    lab.mkdir(parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(prefix='ares-', dir=lab))
    print('Local run', folder.name, flush=True)
    try:
        synthetic = args.mode == 'synthetic'
        if synthetic:
            if not 61 <= args.fields <= 107880:
                raise ValueError('Invalid field count')
            if args.controller:
                rom = controller_test()
                pad = poll_script(args.fields)
            else:
                rom, pad = video_test(fill=True), bytes(args.fields * 4)
            rom = cartridge(rom)
        else:
            if args.rom.stat().st_size > 64*1024*1024 or args.inputs.stat().st_size > 108000*4:
                raise ValueError('Oversize comparison input')
            rom, pad = args.rom.read_bytes(), args.inputs.read_bytes()
            preflight = compare(cartridge(controller_test()), poll_script(90), args.memory, synthetic=True)
            (folder / 'preflight.json').write_text(json.dumps(preflight, indent=2))
            if preflight['status'] != 'pass':
                raise RuntimeError('Synthetic ares preflight failed')
        report = compare(rom, pad, args.memory, synthetic=synthetic, evidence=folder)
        if not synthetic and (report['candidate'] != preflight['candidate'] or report['binary'] != preflight['binary']):
            raise ValueError('Build changed after preflight')
    except (ValueError, RuntimeError, OSError, KeyError, TypeError, subprocess.SubprocessError) as error:
        print(error, file=sys.stderr)
        report = dict(status='blocked' if isinstance(error, (OSError, subprocess.SubprocessError, RuntimeError))
                      else 'invalid', reason=type(error).__name__)
    (folder / 'report.json').write_text(json.dumps(report, indent=2))
    print(report['status'], report.get('divergence') or report.get('reason', ''))
    if report['status'] != 'pass':
        raise SystemExit(1)


if __name__ == '__main__':
    main()
