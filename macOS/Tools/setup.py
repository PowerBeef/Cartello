"""Opt-in local toolchains. Nothing is installed in the player or in global profiles."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
LAB = ROOT / 'target/lab'
NEMU = '4e5d72c7503639f60bd2d6268d6b09d7ee2f045b'
RDP = '1cecd042b2619bc505c12bfdc713808386f2b54d'
INSTRUMENTS = '7396354ddce802fe9ffe39e745fca02fc8a6f1e3'
STABLE = '1.100.1'
NIGHTLY = 'nightly-2026-07-16'
GROUPS = ('base', 'timing', 'cycle', 'cop0hazard', 'vmulf_stress_test',
          'vmacu_stress_test', 'vrcp32_stress_test', 'vrsq32_stress_test', 'cop1_stress_test')


def command(*args, cwd=LAB, env=None):
    subprocess.run(args, cwd=cwd, env=env, check=True)


def checkout(name, repo, rev):
    path = LAB / name
    if not path.exists():
        command('git', 'init', '-q', path)
        command('git', 'remote', 'add', 'origin', 'https://github.com/' + repo + '.git', cwd=path)
        command('git', 'fetch', '--depth=1', 'origin', rev, cwd=path)
        command('git', 'checkout', '-q', '--detach', rev, cwd=path)
    sha = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=path, text=True).strip()
    if sha != rev:
        raise SystemExit(f'Unexpected revision in {path}')
    command('git', 'diff', '--exit-code', '--quiet', 'HEAD', '--', cwd=path)
    return path


def toolchain(nightly=False):
    home = LAB / 'toolchain'
    bindir = home / 'cargo/bin'
    env = dict(os.environ, RUSTUP_HOME=str(home), CARGO_HOME=str(home / 'cargo'),
               RUSTUP_INIT_SKIP_PATH_CHECK='yes', PATH=f'{bindir}:{os.environ["PATH"]}')
    for key in ('CARGO_TARGET_DIR', 'RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'RUSTUP_TOOLCHAIN'):
        env.pop(key, None)
    if not (bindir / 'rustup').is_file():
        url = 'https://static.rust-lang.org/rustup/archive/1.29.4/aarch64-apple-darwin/rustup-init'
        data = urllib.request.urlopen(url, timeout=60).read()
        if hashlib.sha256(data).hexdigest() != '217d1f3386b158fa54c14e234bf59b060abfb955d511e2603e94ace0467796f8':
            raise SystemExit('Unexpected rustup-init digest')
        init = LAB / 'rustup-init'
        init.write_bytes(data)
        init.chmod(0o700)
        command(init, '-y', '--no-modify-path', '--default-toolchain', 'none', env=env)
    versions = [(STABLE, 'rust-analyzer,rust-src,llvm-tools-preview')]
    if nightly:
        versions.append((NIGHTLY, 'rust-src,rustfmt'))
    for version, components in versions:
        command('rustup', 'toolchain', 'install', version, '--profile', 'minimal',
                '--component', components, '--no-self-update', env=env)
    return env


def suite(group):
    path = checkout('nemu', 'thelemmy/nemu64-test', NEMU)
    env = toolchain(True)
    command('cargo', '+' + STABLE, 'install', 'nust64', '--version', '=0.4.1', '--locked', env=env)
    # Panic locations embedded by build-std affect the guest layout and leak
    # local paths. Pass a single encoded argument even for checkouts with spaces.
    env['CARGO_ENCODED_RUSTFLAGS'] = f'--remap-path-prefix={LAB}=/cartello/developer/tests/nemu64v3'
    flags = [] if group == 'base' else ['--no-default-features', '--features', group]
    build_guest(path, env, group, flags)
    if group == 'cop0hazard':
        # Keep the standalone image for diagnosing timer carryover. The upstream
        # default base tests write Compare between Count wrap and software IRQs.
        build_guest(path, env, 'base-cop0hazard', ['--features', 'cop0hazard'])
        build_isolated_hazards(path, env, flags)


def build_isolated_hazards(path, env, flags):
    # Export tracked sources only. Never patch the shared checkout or build
    # the unmodified guests with the diagnostic changes.
    patch = ROOT / 'docs/n64/nemu-count-hazards.patch'
    with tempfile.TemporaryDirectory(dir=LAB) as tmp:
        work = Path(tmp)
        command('git', 'checkout-index', '--all', f'--prefix={work}/', cwd=path)
        command('patch', '-f', '-F', '0', '-p1', '-i', patch, cwd=work)
        source = work / 'src/tests/cop0/mod.rs'
        if hashlib.sha256(source.read_bytes()).hexdigest() != 'baef9d24460fc037e15b4e07879e6c0f981c0df3cfb45c3f8cced4138221bf4a':
            raise ValueError('Unexpected patched Count test')
        # Keep random temp names out of guest panic locations and the ROM hash.
        flags_env = env['CARGO_ENCODED_RUSTFLAGS'] + f'\x1f--remap-path-prefix={work}=/cartello/developer/tests/nemu64v3/isolated'
        build_guest(work, dict(env, CARGO_ENCODED_RUSTFLAGS=flags_env),
                    'isolated-cop0hazard', flags, patch_sha256=hashlib.sha256(patch.read_bytes()).hexdigest())


def build_guest(path, env, group, flags, **metadata):
    command('cargo', '+' + NIGHTLY, 'run', '--locked', '--release', *flags, cwd=path, env=env)
    data = (path / 'target/mips-nintendo64-none/release/n64-systemtest.z64').read_bytes()
    (LAB / f'{group}.z64').write_bytes(data)
    (LAB / f'{group}.json').write_text(json.dumps(dict(group=group, revision=NEMU,
        sha256=hashlib.sha256(data).hexdigest(), **metadata)) + '\n')


def conformance():
    path = checkout('rdp', 'Themaister/parallel-rdp', RDP)
    for parent in [path, path / 'Granite']:
        command('git', 'submodule', 'update', '--init', '--depth=1', '--jobs=3', cwd=parent)
    command('cmake', '-G', 'Ninja', '-B', 'out', '-DCMAKE_POLICY_VERSION_MINIMUM=3.5',
            '-DGRANITE_VULKAN_FOSSILIZE=OFF', '-DGRANITE_RENDERER=OFF', '-DGRANITE_AUDIO=OFF',
            '-DGRANITE_TOOLS=OFF', '-DCMAKE_BUILD_TYPE=Release', cwd=path)
    command('cmake', '--build', 'out', '-j4', '--target', 'rdp-conformance', 'vi-conformance',
            'rdp-validate-dump', cwd=path)


def codspeed():
    import io
    import tarfile

    env = toolchain()
    command('cargo', '+' + STABLE, 'install', 'cargo-codspeed', '--locked', '--version', '=6.2.0',
            '--jobs', '4', env=env)
    runner = 'codspeed-runner-aarch64-apple-darwin'
    url = f'https://github.com/CodSpeedHQ/codspeed/releases/download/v5.8.3/{runner}.tar.gz'
    data = urllib.request.urlopen(url, timeout=90).read()
    if hashlib.sha256(data).hexdigest() != '373ad21abb278213c171b5d50a32a52e3f98fd0d9f8125f0a746c4bc12391dc0':
        raise SystemExit('Unexpected CodSpeed runner digest')
    with tarfile.open(fileobj=io.BytesIO(data), mode='r:gz') as archive:
        archive.extractall(LAB, filter='data')
    command(LAB / runner / 'codspeed', '--version', env=env)


def rust_tools():
    env = toolchain()
    for package, version in (('cargo-llvm-cov', '0.9.4'), ('cargo-show-asm', '0.2.65')):
        command('cargo', '+' + STABLE, 'install', package, '--locked', '--version', '=' + version,
                '--jobs', '4', env=env)


def agents():
    path = checkout('instruments', 'dogo/apple-instruments-mcp', INSTRUMENTS)
    command('uv', 'sync', '--frozen', '--no-dev', '--python', '3.13', cwd=path)
    toolchain()
    command('uv', 'venv', '--python', '3.13', 'analysis', '--allow-existing')
    command('uv', 'pip', 'install', '--python', 'analysis/bin/python', 'serena-agent==2.1.0',
            'mcp==2.2.0', 'duckdb==1.4.4', 'pyyaml==6.0.2')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('tools', nargs='+', choices=['conformance', 'agents', 'rust-tools', 'codspeed', *GROUPS])
    LAB.mkdir(parents=True, exist_ok=True)
    for tool in parser.parse_args().tools:
        if tool == 'agents':
            agents()
        elif tool == 'codspeed':
            codspeed()
        elif tool == 'rust-tools':
            rust_tools()
        elif tool == 'conformance':
            conformance()
        else:
            suite(tool)
