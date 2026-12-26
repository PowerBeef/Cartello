"""Collect local, synthetic evidence for one Apple silicon machine. Never sign a release."""
from pathlib import Path
import argparse
import json
import os
import platform
import re
import subprocess
import sys
import tempfile

from ares_reference import ROOT, reference, sha
from compare import candidate, core_record
from save_compatibility import DIGESTS, PUBLIC
from raster_guests import CASES, pipeline
import raster_extensions as ext

TESTS = ROOT / 'macOS/Tests'
NATIVE = ROOT / 'macOS/Native'


def identity():
    _, _, receipt = reference()
    public = core_record(PUBLIC / 'Contents', 'user')
    if public != json.loads((PUBLIC / 'Contents/Resources/core.json').read_text()):
        raise ValueError('Rebuild the public player')
    subprocess.run(['codesign', '--verify', '--deep', '--strict', PUBLIC], check=True)
    paths = [*NATIVE.glob('*'), TESTS / 'Sandbox/Native.swift', ROOT / 'data/macos/entitlements_child.plist', TESTS / 'timer_handoff.rs', TESTS / 'nemu-timer-cop0hazard.json', *TESTS.glob('*.py'), TESTS / 'Ares/main.cpp',
             ROOT / 'macOS/Tools/qualify_native.py', ROOT / 'macOS/Tools/trace_contracts.py']
    return dict(public=public, profile=candidate(), reference=receipt, fixtures=DIGESTS,
                probes={str(p.relative_to(ROOT)): sha(p.read_bytes()) for p in paths if p.is_file()})


def capture(jobs=1):
    if platform.machine() != 'arm64' or platform.system() != 'Darwin':
        raise SystemExit('Run on Apple silicon')
    root = ROOT / 'target/lab/native-evidence'
    root.mkdir(parents=True, exist_ok=True)
    folder = Path(tempfile.mkdtemp(prefix='machine-', dir=root))
    print('Local evidence', folder.name, flush=True)
    info = dict(schema=1, scope='isolated synthetic checks on this host', status='incomplete',
                os=platform.mac_ver()[0], chip=subprocess.check_output(
                    ['sysctl', '-n', 'machdep.cpu.brand_string'], text=True).strip(),
                ram=int(subprocess.check_output(['sysctl', '-n', 'hw.memsize'])),
                tools=subprocess.check_output(['xcodebuild', '-version'], text=True).strip(),
                signing='ad hoc', steps=[])
    dest = folder / 'report.json'
    dest.write_text(json.dumps(info, indent=2))

    def check(script, *args, metal=False):
        print(script, *args, flush=True)
        env = {k:v for k,v in os.environ.items() if not k.startswith(('CARTELLO_', 'MTL_', 'METAL_'))}
        if script == 'native_player':
            env['CARTELLO_TEST_PUBLIC_CODEC'] = '1'
        if metal:
            env.update(MTL_DEBUG_LAYER='1', MTL_SHADER_VALIDATION='0')
        log = folder / f'{len(info["steps"])}-{script}.log'
        step = dict(test=script, args=args, status='incomplete', log=log.name)
        info['steps'].append(step)
        dest.write_text(json.dumps(info, indent=2))
        with log.open('xb') as stdout:
            subprocess.run([sys.executable, '-B', TESTS / (script+'.py'), *args], check=True,
                           cwd=ROOT, env=env, stdout=stdout, stderr=subprocess.STDOUT, timeout=(3900//min(jobs, 3)) if script == 'native_player' else 240)
        text = log.read_text(errors='replace')
        if metal and not re.search(r'(machine|native-player)\[.*Metal API Validation Enabled', text):
            raise ValueError('Metal API validation not confirmed')
        if script == 'native_sandbox':
            digests = re.findall(r'90 ares fields passed (JIT|scalar) ([0-9a-f]{64})$', text, re.M)
            if [r[0] for r in digests] != ['JIT', 'scalar'] or digests[0][1] != digests[1][1]:
                raise ValueError('Missing sandbox results')
            step['filtered'] = digests[0][1]
        if script == 'native_contracts':
            observed = re.findall(r'(?m)^([48]) MiB (warm|widths|branches|pi|streaming) pairs 3 ', text)
            audio = re.findall(r'(?m)^([48]) MiB audio (-8|0|8) (ares|candidate) 3 x 22784 active words$', text)
            media = re.findall(r'(?m)^([48]) MiB Pak read/write/reopen (ares|candidate) 3 pairs$', text)
            if (sorted(observed) != sorted((m,k) for m in '48' for k in ('warm','widths','branches','pi','streaming'))
                or sorted(audio) != sorted((m,o,s) for m in '48' for o in ('-8','0','8') for s in ('ares','candidate'))
                or sorted(media) != sorted((m,s) for m in '48' for s in ('ares','candidate'))):
                raise ValueError('Incomplete hardware or media observations')
            meters = re.findall(r'(?m)^([48]) MiB DP ([12]) ([01]) worker \((\d+), (\d+), 0\) ares \((\d+), (\d+), (\d+)\)$', text)
            if sorted(r[:3] for r in meters) != sorted((m,c,i) for m in '48' for c in '12' for i in '01'):
                raise ValueError('Missing DP counter observations')
            step['dp_counters'] = meters
            swaps = re.findall(r'(?m)^([48]) MiB color swaps 3 pairs, 62 fields, 2 quiet controls$', text)
            if sorted(swaps) != ['4','8']:
                raise ValueError('Missing color image or observer checks')
            for mb in (4,8):
                if f"{mb} MiB VI origin 3 pairs, 90 blanking fields, 9 split checks" not in text:
                    raise ValueError("Missing controller-driven VI evidence")
                if f"{mb} MiB VI pitch 3 pairs, 3 fixed, 2 live, live matches " not in text:
                    raise ValueError("Missing VI pitch evidence")
            step.update(components=observed, audio=audio, media=media, swaps=swaps,
                        live_pitch=re.findall(r'(?m)^([48]) MiB VI pitch .* live matches (\d+)$', text))
        if script == 'timer_probe':
            from timer_probe import LABELS, RUNS
            groups = re.split(r'(?m)^([48]) MiB (\d+) boots each$', text)
            if len(groups) != 7 or groups[1::3] != ['4', '8']:
                raise ValueError('Missing timer checks')
            step['observations'] = {}
            for mb, boots, block in zip(groups[1::3], groups[2::3], groups[3::3], strict=True):
                values = re.findall(r'(?m)^(\w+) +ares=(0x[0-9a-f]+) worker=(0x[0-9a-f]+)$', block)
                if (int(boots) != RUNS or tuple(k for k, _, _ in values) != LABELS
                        or any(a != b for _, a, b in values)):
                    raise ValueError('Missing or differing timer observations')
                step['observations'][mb] = {k: int(a,16) for k,a,_ in values}
        if script == 'native_player':
            worker = re.search(r'^Worker ([0-9a-f]{64}) Metal ([0-9a-f]{64}) ares ([0-9a-f]{64})$', text, re.M)
            if not worker or worker[3] != info['inputs']['reference']['binary']:
                raise ValueError('Unverified native run')
            rows = [json.loads(line) for line in text.splitlines() if line.startswith('{"compiled":')]
            for mb in (4, 8):
                if f'CPU and bus boundaries passed {mb} MiB' not in text:
                    raise ValueError('Missing chain and bus checks')
                if f'Public reader accepted native v1 {mb} MiB slot' not in text:
                    raise ValueError('Missing v1 import')
                if not all(r['grants']['local'] and all(r['grants']['served'].values()) and all(r['grants']['banks'].values())
                           for r in rows if r['memory'] == mb and r['case'] == 'scheduler'):
                    raise ValueError('Missing RI or DMEM overlap evidence')
                for case in ('mixed', 'dma', 'scheduler', 'triangle', 'overlap', 'clip', 'coverage', 'depth', 'texture', *CASES):
                    case_rows = [r for r in rows if r['memory'] == mb and r['case'] == case]
                    if (len(case_rows) != 3 or any(r['fields'] != 90 for r in case_rows)
                            or sum(r['delayed'] for r in case_rows) != 1
                            or sum(r['refused'] for r in case_rows) != int(case in ('triangle','overlap','coverage','depth','texture',*CASES))
                            or sum(r['restored'] for r in case_rows) != int(case in ('mixed', 'dma', 'scheduler', 'clip'))):
                        raise ValueError('Incomplete native comparison')
            denied = [json.loads(line) for line in text.splitlines() if line.startswith('{"denied":')]
            if ([r['denied'] for r in denied] != [4, 8] or any(
                    r['fields'] != 90 or r['translated'] or r['restored'] != 1 for r in denied)):
                raise ValueError('Missing integrated JIT denial check')
            step['denial'] = denied
            if any(r['dp'] != (2 if r['case'] in ('reuse','resume') else 1)
                   or bool(re.fullmatch('[a-f0-9]{64}', r.get('filtered',''))) != (r['case'] in ext.DISPLAYS)
                   for r in rows):
                raise ValueError('Incomplete TMEM or VI validation')
            for r in rows:
                if r['case'] in CASES:
                    expected = (19200 if r['case'] in ext.HALF else 38400) + {
                        'perspective':16, 'modulate':16, 'layered':38416, 'filter':16,
                        'palette':12, 'sparse':12, 'reuse':16, 'gradient':38400, **ext.GRANTS, **pipeline.GRANTS, **ext.targets.GRANTS
                    }.get(r['case'], 0)
                    if r['grants']['served']['raster'] != expected:
                        raise ValueError(f"Unexpected {r['case']} bus traffic")
            if len(rows) != 6*(9+len(CASES)):
                raise ValueError('Unexpected native comparison')
            step.update(worker=worker[1], metal=worker[2], source_fields=sum(row['fields'] for row in rows), pairs=rows)
        if script == 'compare':
            name = re.search(r'^Local run (ares-[a-z0-9_]{8})$', text, re.M)
            if not name:
                raise ValueError('Missing replay identity')
            path = ROOT / 'target/lab/behavior' / name[1] / 'report.json'
            report = json.loads(path.read_text())
            if (report.get('synthetic') is not True or report['reference'] != 'ares'
                    or report['status'] != 'pass' or report['candidate'] != info['inputs']['profile']
                    or report['binary'] != info['inputs']['reference']['binary']):
                raise ValueError('Invalid synthetic replay evidence')
            step.update(replay=name[1], sha256=sha(path.read_bytes()))
        step['status'] = 'pass'
        dest.write_text(json.dumps(info, indent=2))

    info['inputs'] = identity()
    check('save_compatibility')
    check('compare', 'synthetic')
    for mb in ('4', '8'):
        check('compare', 'synthetic', '--controller', '--memory', mb)
    check('native_execution')
    check('native_metal', metal=True)
    check('native_contracts')
    check('timer_probe')
    check('native_player', '--jobs', str(jobs), metal=True)
    check('native_sandbox')
    if identity() != info['inputs']:
        raise ValueError('Inputs changed during collection')
    info['status'] = 'pass'
    dest.write_text(json.dumps(info, indent=2))
    print('Synthetic host checks passed on', info['chip'])


if __name__ == '__main__':
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument('--jobs', type=int, choices=(1, 2, 3, 6), default=1,
                      help='Maximum concurrent isolated cold boots')
    capture(args.parse_args().jobs)
