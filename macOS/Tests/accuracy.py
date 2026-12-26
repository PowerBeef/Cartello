"""Run pinned nemu64-test groups against guest assertions."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re
import tempfile

from graphics import run

ROOT = Path(__file__).resolve().parents[2]
LAB = ROOT / 'target/lab'
PUBLIC = ROOT / 'target/Cartello.app'
CATEGORIES = {'base': 'Base', 'timing': 'Timing', 'cycle': 'Cycle', 'cop0hazard': 'CP0-hazards'}
COP1_STRESS = 'cop1_stress_test'
COP1_OPERATIONS = 'ADD.S ADD.D SUB.S SUB.D MUL.S MUL.D DIV.S DIV.D SQRT.S SQRT.D CVT.S.W CVT.W.S'.split()
CP0_TIMER = 'timer-cop0hazard'
CP0_WITH_BASE = 'base-cop0hazard'
CP0_ISOLATED = 'isolated-cop0hazard'
CP0_NAMES = '8cb58d28d8a123b8d5b38317f60a172af69c19ac4f25c13edbf2644deb54994f'


def parse(text, group):
    if 'Exception storm detected' in text or 'no tests were executed' in text:
        raise ValueError('Guest aborted or executed no tests')
    headers = re.findall(r'^n64-systemtest (\S+) \(base=(\d) timing=(\d) cycle=(\d) cp0-hazards=(\d)\)$', text, re.M)
    groups = ('base', 'cop0hazard') if group == CP0_WITH_BASE else (group,)
    if group in (CP0_ISOLATED, CP0_TIMER):
        groups = ('cop0hazard',)
    if len(headers) != 1 or headers[0][1:] != tuple(str(int(key in groups)) for key in CATEGORIES):
        raise ValueError('Missing, duplicated or mismatched suite banner')
    counts = re.findall(r'(\S+): Failed (\d+) of (\d+) tests \(\d+% success rate\)', text)
    names = re.findall(r'^Running (.+?)\.\.\.$', text, re.M)
    if ([row[0] for row in counts] != [CATEGORIES.get(key, 'Base') for key in groups]
            or not names or text.count('Slowest tests:') != 1 or not text.endswith('\n')):
        raise ValueError('Incomplete or unexpected guest summary')
    sections = {label: dict(failed=int(errors), total=int(size)) for label, errors, size in counts}
    if any(c['failed'] > c['total'] or c['total'] == 0 for c in sections.values()):
        raise ValueError('Invalid guest section counts')
    failed = sum(c['failed'] for c in sections.values())
    total = sum(c['total'] for c in sections.values())
    # One named test can have thousands of values. Include the value descriptor
    # in the identity and count repeated failures without storing guest logs.
    faults = re.findall(r"^Test '(.+?)'([^\n]*?) failed(?: with (?:unknown )?exception)?:", text, re.M)
    if len(faults) != failed:
        raise ValueError(f'Inconsistent guest counts ({len(faults)} failures reported, expected {failed}/{total})')
    identities = collections.Counter(hashlib.sha256(json.dumps(pair).encode()).hexdigest() for pair in faults)
    result = dict(version=headers[0][0], group=group, total=total, failed=failed,
                  names_digest=hashlib.sha256(json.dumps(names).encode()).hexdigest(),
                  failures=identities, by_test=collections.Counter(name for name, _ in faults))
    if group == COP1_STRESS and (total != len(COP1_OPERATIONS)
                                 or names != [f'{op} (randomized - stresstest)' for op in COP1_OPERATIONS]):
        raise ValueError('COP1 stress requires all twelve randomized operation groups in order')
    if group == CP0_TIMER:
        # Removing exactly one new case must recover the original five in order.
        probe = 'Count wrap, simultaneous IP7 and IP0, Compare acknowledgement'
        if (total != 6 or len(names) != 6 or names[2] != probe or
                hashlib.sha256(json.dumps(names[:2]+names[3:]).encode()).hexdigest() != CP0_NAMES):
            raise ValueError('Expected timer handoff between Count and the unmodified IRQ tests')
    if group == CP0_ISOLATED and (total != 5 or result['names_digest'] != CP0_NAMES):
        raise ValueError('Isolated run must execute the original five hazards in order')
    if group == CP0_WITH_BASE:
        result['sections'] = sections
    return result


def compare(before, after):
    for key in ('group', 'version', 'revision', 'sha256', 'total', 'names_digest'):
        if before[key] != after[key]:
            raise ValueError('Different suite inputs or test manifest: ' + key)
    if after['group'] == CP0_TIMER:
        if before['probe_sha256'] != after['probe_sha256'] or before['failed'] or after['failed']:
            raise ValueError('Timer handoff requires the same probe and all six passes')
    if after['group'] == CP0_ISOLATED:
        if before['patch_sha256'] != after['patch_sha256'] or before['failed'] or after['failed']:
            raise ValueError('Isolated COP0 requires the same patch and five passes')
    if after['group'] == CP0_WITH_BASE:
        for label in ('Base', 'CP0-hazards'):
            if before['sections'][label]['total'] != after['sections'][label]['total']:
                raise ValueError('Different guest section totals')
    if 'failure_digest' in before:
        digest = hashlib.sha256(json.dumps(after['failures'], sort_keys=True).encode()).hexdigest()
        if before['failed'] != after['failed'] or digest != before['failure_digest']:
            raise ValueError('Failure set changed. Review additions and fixes against a full local baseline.')
        return 0
    return sum((collections.Counter(after['failures']) - collections.Counter(before['failures'])).values())


def checked_guest(group):
    if group in (CP0_WITH_BASE, CP0_ISOLATED, CP0_TIMER) and not all((LAB / f'{group}.{ext}').is_file() for ext in ('json', 'z64')):
        raise ValueError('Build the COP0 guests with python3 -B macOS/Tools/setup.py cop0hazard')
    metadata = json.loads((LAB / f'{group}.json').read_text())
    if group == CP0_TIMER:
        probe = Path(__file__).with_name('timer_handoff.rs')
        if metadata.get('probe_sha256') != hashlib.sha256(probe.read_bytes()).hexdigest():
            raise ValueError('Rebuild the timer guest after changing its probe')
    if group == CP0_ISOLATED:
        patch = ROOT / 'docs/n64/nemu-count-hazards.patch'
        if metadata.get('patch_sha256') != hashlib.sha256(patch.read_bytes()).hexdigest():
            raise ValueError('Rebuild the isolated COP0 guest after changing the patch')
    game = LAB / f'{group}.z64'
    if (metadata['group'] != group or metadata['revision'] != '4e5d72c7503639f60bd2d6268d6b09d7ee2f045b'
            or hashlib.sha256(game.read_bytes()).hexdigest() != metadata['sha256']):
        raise ValueError('Rebuild this group with macOS/Tools/setup.py')
    return game, metadata


def guest(group, app, timeout):
    game, metadata = checked_guest(group)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / '.cartello-test').touch()
        log = root / 'isviewer.txt'

        def finished():
            if not log.exists():
                return False
            with log.open('rb') as stream:
                stream.seek(max(0, log.stat().st_size - 4096))
                tail = stream.read()
            return (b'Slowest tests:' in tail and tail.endswith(b'\n')
                    or b'Exception storm detected' in tail or b'no tests were executed' in tail)

        try:
            # The pinned COP1 workload executes 28 million randomized cases.
            # The normal cap can stop it during ADD.D, long before the summary.
            fields = 360000 if group == COP1_STRESS else 12000
            run(app, game, 'kosmickrisp', root, fields=fields, readback=False, uncapped=True,
                extra={'CARTELLO_TEST_ISVIEWER': '1'}, options={'vsync': False, 'upscale': 1},
                timeout=timeout, stop_when=finished)
            return parse(log.read_text(), group) | metadata
        except Exception as error:
            text = log.read_text(errors='replace') if log.exists() else ''
            last = re.findall(r'^Running (.{1,180})\.\.\.$', text, re.M)
            raise RuntimeError(f'Guest stopped at {last[-1:]!r}: {error}') from error


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('group', choices=[*CATEGORIES, 'vmulf_stress_test',
                        'vmacu_stress_test', 'vrcp32_stress_test', 'vrsq32_stress_test', COP1_STRESS])
    variants = parser.add_mutually_exclusive_group()
    variants.add_argument('--timer', action='store_true',
                          help='Run the original hazards with a sixth assertion for simultaneous IP7 and IP0')
    variants.add_argument('--isolated', action='store_true',
                          help='Standalone diagnostic acknowledging only a timer raised by Count wrap')
    variants.add_argument('--standalone', action='store_true',
                          help='Run the original hazard-only guest without the base Compare tests')
    parser.add_argument('--output', type=Path)
    parser.add_argument('--baseline', type=Path)
    parser.add_argument('--timeout', type=int)
    args = parser.parse_args()
    limit = 3600 if args.group == COP1_STRESS else 600
    if args.timeout is None:
        args.timeout = 1800 if args.group == COP1_STRESS else 80
    if not 1 <= args.timeout <= limit:
        parser.error(f'Use a timeout between 1 and {limit} seconds')
    if (args.standalone or args.isolated or args.timer) and args.group != 'cop0hazard':
        parser.error('--standalone, --timer and --isolated only apply to cop0hazard')
    if args.group == 'cop0hazard':
        if args.timer:
            print('Running COP0 hazards with the timer handoff test.', flush=True)
            args.group = CP0_TIMER
        elif args.isolated:
            print('Running isolated COP0 diagnostic with Count cleanup.', flush=True)
            args.group = CP0_ISOLATED
        elif args.standalone:
            print('Running standalone COP0 hazards without the base Compare tests.', flush=True)
        else:
            print('Running COP0 hazards with the upstream default base tests.', flush=True)
            args.group = CP0_WITH_BASE
    result = guest(args.group, PUBLIC, args.timeout)
    if args.output:
        with args.output.open('x') as stream:
            print(json.dumps(result, sort_keys=True), file=stream)
    for label, counts in result.get('sections', {args.group: result}).items():
        print(label, counts['total'] - counts['failed'], 'passed of', counts['total'],
              'with', counts['failed'], 'known or new failures')
    print('Largest groups:', result['by_test'].most_common(6))
    if args.baseline:
        manifests = {Path(__file__).with_name('nemu-' + group + '.json').resolve()
                     for group in ('base', 'timing', 'cycle', 'cop1-stress', CP0_ISOLATED, CP0_WITH_BASE, CP0_TIMER)}
        if args.baseline.resolve() not in manifests:
            raise ValueError('Use a checked-in guest manifest only')
        compare(json.loads(args.baseline.read_text()), result)
    if result['failed']:
        raise SystemExit('Guest assertion failed')


if __name__ == '__main__':
    main()
