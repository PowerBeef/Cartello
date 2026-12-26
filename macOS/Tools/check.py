"""Run Cartello checks by tier. Independent lanes run in parallel, steps in a lane run in order.

auto      choose lanes from the files not yet pushed to main (default)
fast      formatting, Swift lint, Python tests and whitespace
core      fast, both Clippy configurations, public dependencies, unit tests and vector lanes
app       fast, Swift types and unit tests
graphics  release.py native. Builds both apps and needs an active desktop
release   release.py all. Adds the RustSec audits and needs network access
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / 'macOS/Dependencies'))
import local_checks

LOGS = ROOT / 'target/checks'
PYTHON = [sys.executable, '-B']
CLIPPY = ['cargo', 'clippy', '--locked', '--lib', '--tests']
STRICT = ['--', '-D', 'warnings']


def shared(name):
    return [*PYTHON, '-c', 'import sys; sys.path.insert(0, "macOS/Dependencies"); '
            f'import local_checks; local_checks.{name}()']


# Work is committed on main, so compare with the pushed main. A checkout without a remote has only the local one.
BASE = 'git merge-base HEAD origin/main 2>/dev/null || git merge-base HEAD main'
# A scratch index makes untracked files visible to git without staging them.
WHITESPACE = f'''index=$(mktemp) && trap 'rm -f "$index"' EXIT && cp "$(git rev-parse --git-path index)" "$index" &&
export GIT_INDEX_FILE="$index" && git add --intent-to-add . && git diff --check "$({BASE})"'''

FAST = {
    'rustfmt': [['cargo', 'fmt', '--all', '--', '--check']],
    'swift-lint': [['xcrun', 'swift-format', 'lint', '--strict', '--recursive', 'macOS']],
    'python': [[*PYTHON, '-m', 'unittest', 'discover', '-s', 'macOS/Tests']],
    'whitespace': [['sh', '-c', WHITESPACE]],
}
UNIT = ['./macOS/build.sh', 'test']
CORE = {
    'rust': [shared('dependencies'), UNIT],
    'clippy': [[*CLIPPY, *STRICT], [*CLIPPY, '--all-features', *STRICT]],
    'vectors': [['cargo', 'test', '--locked', '--manifest-path', 'macOS/Benchmarks/Cargo.toml', '--test', 'lanes']],
}
APP = {'swift-types': [shared('swift_types')], 'rust': [UNIT]}

CORE_PATHS = ('src/', 'parallel-rdp/', 'retroachievements', 'build.rs', 'Cargo.', 'rust-toolchain.toml', '.cargo/',
              'data/cheats.json', 'data/ui/', 'macOS/Benchmarks/', 'macOS/Native/', 'macOS/build.sh')
APP_PATHS = ('macOS/App/', 'macOS/Shared/', 'macOS/Player/', 'macOS/Covers/', 'macOS/Info.plist', 'macOS/build.sh',
             'src/ui/apple.rs', 'macOS/Dependencies/sparkle.py', 'macOS/Tests/MacTests.swift')
# Checks that are named but never started, because they need built apps, a desktop or the network.
FOLLOW_UP = {
    'check.py graphics': ('parallel-rdp/', 'src/ui/video.rs', 'src/device/rdp', 'src/device/vi.rs', 'data/shader/',
                          'macOS/Dependencies/Vulkan', 'macOS/Dependencies/p', 'macOS/Dependencies/shaders.py',
                          'macOS/build.sh'),
    'macOS/Tests/save_compatibility.py': ('src/savestates.rs', 'src/ui/storage.rs', 'src/device',
                                          'macOS/Tests/Fixtures/'),
    'macOS/Tests/save_reliability.py': ('src/savestates.rs', 'src/ui/storage.rs', 'src/ui/apple.rs',
                                        'macOS/Player/'),
    'macOS/Tests/cheats.py': ('src/cheats.rs', 'data/cheats.json', 'macOS/Shared/Cheats.swift',
                              'macOS/App/CheatSheet.swift'),
    'macOS/Tests/invalid_inputs.py': ('src/ui/apple.rs', 'macOS/Player/', 'src/device/cart'),
    'macOS/Tests/updates.py': ('macOS/App/Update', 'macOS/App/SoftwareUpdates.swift', 'macOS/Dependencies/sparkle.py',
                               'macOS/Info.plist'),
    'release.py audit': ('Cargo.lock', 'macOS/Benchmarks/Cargo.lock'),
    'macOS/Tests/sandbox_access.py': ('data/macos/', 'macOS/App/ROMAccess.swift', 'macOS/Player/', 'src/ui/apple.rs',
                                       'macOS/Tests/Sandbox/Probe.swift'),
    'a before/after speed result (cartello-perf)': ('src/device', 'parallel-rdp/', 'src/ui/video.rs',
                                                    'src/ui/audio.rs'),
}


def changed():
    """Tracked and untracked paths that differ from the pushed main."""
    def git(*args):
        return subprocess.check_output(['git', *args], cwd=ROOT, text=True)
    base = subprocess.check_output(['sh', '-c', BASE], cwd=ROOT, text=True).strip()
    names = git('diff', '--name-only', '--no-renames', '-z', base) + git('ls-files', '-z', '--others', '--exclude-standard')
    return sorted(set(filter(None, names.split('\0'))))


def choose(tier, paths=()):
    """Return the lanes for a tier and any runtime checks left for the caller."""
    lanes = dict(FAST)
    core = tier == 'core' or (tier == 'auto' and any(p.startswith(CORE_PATHS) for p in paths))
    app = tier == 'app' or (tier == 'auto' and any(p.startswith(APP_PATHS) for p in paths))
    if app:
        lanes |= APP
    if core:
        lanes |= CORE
    remaining = [name for name, prefixes in FOLLOW_UP.items() if name in paths or any(p.startswith(prefixes) for p in paths)]
    return lanes, remaining


def run_lane(name, steps):
    env = dict(os.environ)
    # Cargo locks its target directory. Separate caches let these lanes run beside the unit tests.
    if name in ('clippy', 'vectors'):
        env['CARGO_TARGET_DIR'] += '-clippy' if name == 'clippy' else '-lanes'
    log = LOGS / f'{name}.log'
    started = time.monotonic()
    with log.open('w') as output:
        for step in steps:
            print('+', *step, file=output, flush=True)
            code = subprocess.run(step, cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=output,
                                  stderr=subprocess.STDOUT).returncode
            if code:
                break
    print(f'{"FAIL" if code else "pass"}  {name:<12} {time.monotonic() - started:6.1f} s', flush=True)
    return code


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('tier', nargs='?', default='auto',
                        choices=['auto', 'fast', 'core', 'app', 'graphics', 'release'])
    parser.add_argument('--list', action='store_true', help='show the chosen lanes without running them')
    args = parser.parse_args()
    if args.tier in ('graphics', 'release'):
        command = [*PYTHON, 'macOS/Dependencies/release.py', 'native' if args.tier == 'graphics' else 'all']
        print('+', *command, flush=True)
        return 0 if args.list else subprocess.run(command, cwd=ROOT).returncode
    lanes, remaining = choose(args.tier, changed())
    print('Lanes:', ', '.join(lanes), flush=True)
    failed = []
    if not args.list:
        if 'rust' in lanes:
            local_checks.mac_environment()
        LOGS.mkdir(parents=True, exist_ok=True)
        with ThreadPoolExecutor(len(lanes)) as pool:
            codes = dict(zip(lanes, pool.map(run_lane, lanes, lanes.values())))
        failed = [name for name, code in codes.items() if code]
        for name in failed:
            log = LOGS / f'{name}.log'
            print(f'\n--- {name}, full log in {log.relative_to(ROOT)}')
            print('\n'.join(log.read_text(errors='replace').splitlines()[-40:]))
    for name in remaining:
        print('Not run, needed for these changes:', name)
    return int(bool(failed))


if __name__ == '__main__':
    raise SystemExit(main())
