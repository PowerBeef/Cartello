"""Hardened, separately sandboxed XPC execution probe. No production signing changes."""
from pathlib import Path
import os
import plistlib
import subprocess
import tempfile
import uuid

ROOT = Path(__file__).resolve().parents[2]
NATIVE = ROOT / "macOS/Native"


def run(*args):
    subprocess.run(args, cwd=ROOT, timeout=90, check=True)


def bundle(folder, name, identity, service):
    contents = folder / 'Contents'
    executable = contents / 'MacOS' / name
    executable.parent.mkdir(parents=True)
    info = dict(CFBundleExecutable=name, CFBundleIdentifier=identity, CFBundleName=name,
                CFBundlePackageType='XPC!' if service else 'APPL', CFBundleVersion='1')
    if service:
        info['XPCService'] = {'ServiceType': 'Application'}
    else:
        info['LSUIElement'] = True
    (contents / 'Info.plist').write_bytes(plistlib.dumps(info))
    return executable


def main():
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp)
        run('rustc', '--edition=2024', '--test', NATIVE / 'arm64.rs', '-o', work / 'tests')
        run(work / 'tests')
        run('rustc', '--edition=2024', '--crate-type=staticlib', '--cfg', 'cartello_probe', '-C', 'panic=abort', '-O',
            NATIVE / 'arm64.rs', '-o', work / 'alu.a')
        cc = ['xcrun', 'clang', '-O2', '-arch', 'arm64', '-mmacosx-version-min=27.0', '-Wall', '-Werror']
        run(*cc, '-c', NATIVE / 'execution.c', '-o', work / 'execution.o')
        link = work / 'link-test'
        run('rustc', '--edition=2024', '--crate-type=staticlib', '--cfg', 'cartello_native',
            '-C', 'panic=abort', '-O', NATIVE / 'arm64.rs', '-o', work / 'machine.a')
        run(*cc, NATIVE / 'link_test.c', work / 'machine.a', '-o', link)
        ent = work / 'links.plist'
        ent.write_bytes(plistlib.dumps({'com.apple.security.cs.allow-jit': True,
                                       'com.apple.security.cs.jit-write-allowlist': True}))
        run('codesign', '--force', '--options', 'runtime', '--timestamp=none', '--sign', '-',
            '--entitlements', ent, link)
        run(link)
        for enabled in (False, True):
            identity = 'org.local.cartello.executionprobe.' + uuid.uuid4().hex
            app = work / (identity + '.app')
            service = app / 'Contents/XPCServices' / (identity + '.Machine.xpc')
            parent = bundle(app, 'Probe', identity, False)
            child = bundle(service, 'Machine', identity + '.Machine', True)
            flags = [*cc, '-fobjc-arc', '-framework', 'Foundation', NATIVE / 'probe.m']
            run(*flags, '-o', parent)
            run(*flags, '-DCARTELLO_SERVICE', work / 'execution.o', work / 'alu.a', '-o', child)
            sandbox = {'com.apple.security.app-sandbox': True}
            grants = dict(sandbox)
            if enabled:
                grants['com.apple.security.cs.allow-jit'] = True
                grants['com.apple.security.cs.jit-write-allowlist'] = True
            for subject, rights in [(service, grants), (app, sandbox)]:
                grant = work / 'grants.plist'
                grant.write_bytes(plistlib.dumps(rights))
                run('codesign', '--force', '--sign', os.getenv('CARTELLO_PROBE_IDENTITY', '-'),
                    '--options', 'runtime', '--timestamp=none', '--entitlements', grant, subject)
                actual = subprocess.check_output(['codesign', '-d', '--entitlements', '-', '--xml', subject])
                if plistlib.loads(actual) != rights:
                    raise ValueError('Incorrect sandbox or JIT entitlements')
            run('codesign', '--verify', '--strict', '--deep', app)
            result = subprocess.run([parent], timeout=35)
            if result.returncode != (0 if enabled else 20):
                raise RuntimeError(f'Unexpected execution status {result.returncode}, JIT enabled = {enabled}')
            print('4096 blocks, 826 terminal cases, 216 memory lanes, 800 HI/LO cases, 208 FP checks and delay slots passed in the sandboxed service' if enabled
                  else 'JIT denied as expected, scalar result checked')


if __name__ == '__main__':
    main()
