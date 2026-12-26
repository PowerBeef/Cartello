"""Exercise the native worker with pinned hardware assertion guests. No game baselines."""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile
import time

import accuracy
from native_player import build, lowered, chain_stats, bus_stats, schedule_stats, grant_stats


def check(exe, group):
    game, meta = accuracy.checked_guest(group)
    with tempfile.TemporaryDirectory() as name:
        path = Path(name)
        (path / '.cartello-test').touch()
        (path / 'test.z64').write_bytes(game.read_bytes())
        env = dict(HOME=name, PATH='/usr/bin:/bin', TMPDIR=tempfile.gettempdir(),
                   CARTELLO_TEST_DATA=name, CARTELLO_TEST_ISVIEWER='1',
                   CARTELLO_TEST_METALLIB=str(exe.parent / 'probe.metallib'))
        started = time.monotonic()
        timeout = 1800 if group == accuracy.COP1_STRESS else 120
        result = subprocess.run([exe, '8'], cwd=name, env=env, timeout=timeout,
                                stdout=subprocess.PIPE, text=True)
        log = path / 'isviewer.txt'
        if result.returncode:
            if log.exists():
                print(log.read_text(errors='replace')[-320:])
            result.check_returncode()
        summary = accuracy.parse(log.read_text(), group)
        if group == 'cop0hazard':
            if summary['total'] != 5 or summary['names_digest'] != accuracy.CP0_NAMES:
                raise ValueError('Unexpected standalone CP0 group')
        else:
            label = 'cop1-stress' if group == accuracy.COP1_STRESS else group
            manifest = json.loads(Path(__file__).with_name(f'nemu-{label}.json').read_text())
            if group == accuracy.CP0_TIMER and meta['probe_sha256'] != manifest['probe_sha256']:
                raise ValueError('Unexpected timer handoff probe')
            for key in ('group', 'version', 'revision', 'sha256', 'total', 'names_digest'):
                if (summary | meta)[key] != manifest[key]:
                    raise ValueError('Changed conformance input: ' + key)
        if 'EXECUTION scalar fallback' in result.stdout.splitlines():
            raise ValueError('Native guest entered scalar fallback')
        row, = [line for line in result.stdout.splitlines() if line.startswith('NATIVE ')]
        _, compiled, reused, scalar, _, _, dma, rsp, translated, longest, _ = row.split()
        if not (int(compiled) and int(reused) and int(translated) and 1 < int(longest) <= 8):
            raise ValueError('Native CPU was not exercised')
        counters = lowered(result.stdout)
        chains = chain_stats(result.stdout)
        schedule = schedule_stats(result.stdout, int(rsp))
        if group == 'base' and not all(schedule[k] for k in ('restarts','line_stalls','posted','slots')):
            raise ValueError(f'Missing scheduler coverage {schedule}')
        if group == 'base' and (chains['depth'] < 3 or not chains['hits']):
            raise ValueError('Missing native chain coverage')
        if group == 'base' and min(counters.values()) == 0:
            raise ValueError(f'Base guest missed a translated path {counters}')
        if group == accuracy.COP1_STRESS and not counters['fp']:
            raise ValueError('Stress guest missed native COP1')
        print(json.dumps(dict(group=group, chains=chains, schedule=schedule, grants=grant_stats(result.stdout, schedule), bus=bus_stats(result.stdout), lowered=counters, guest=meta['sha256'], passed=summary['total']-summary['failed'],
                              total=summary['total'], failures=summary['by_test'], translated=int(translated),
                              compiled=int(compiled), reused=int(reused), seconds=round(time.monotonic()-started,3),
                              interpreted=int(scalar), longest=int(longest), dma=int(dma), rsp=int(rsp))), flush=True)
        return summary['failed']


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    choices = [*accuracy.CATEGORIES, accuracy.CP0_WITH_BASE, accuracy.CP0_ISOLATED, accuracy.CP0_TIMER, accuracy.COP1_STRESS]
    parser.add_argument('groups', nargs='+', choices=choices)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as name:
        exe = build(Path(name))
        failed = sum(check(exe, group) for group in args.groups)
        if failed:
            raise SystemExit(f'{failed} guest assertions failed')


if __name__ == '__main__':
    main()
