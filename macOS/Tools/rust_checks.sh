#!/bin/bash
# Keep analyzer dependencies and compiler settings out of the packaged build.
set -euo pipefail
cd "$(dirname "$0")/../.."
export RUSTUP_HOME="$PWD/target/lab/toolchain" RUSTUP_TOOLCHAIN=1.100.1
export PATH="$RUSTUP_HOME/cargo/bin:$PATH"
export CARGO_HOME="${CARGO_HOME:-$PWD/target/cargo-home}"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
export LIBCLANG_PATH="$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib"
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARTELLO_PROFILE_BUILD CARTELLO_TRIAL_UNORM
tools="$RUSTUP_HOME/cargo/bin"
if [[ ${1:-} == codspeed ]]; then
    runner="$PWD/target/lab/codspeed-runner-aarch64-apple-darwin/codspeed"
    if [[ ! -x "$tools/cargo-codspeed" || ! -x "$runner" ]]; then
        echo "Run python3 -B macOS/Tools/setup.py codspeed first." >&2
        exit 1
    fi
    # The macOS runner otherwise tries to install a profileable Bash itself.
    if [[ ! -x /opt/homebrew/bin/bash ]]; then
        echo "CodSpeed on Apple silicon requires Homebrew Bash. Use cargo bench for plain timings." >&2
        exit 1
    fi
    umask 077
    out=$(mktemp -d "$PWD/target/lab/codspeed-XXXXXXXX")
    echo "Local CodSpeed profile: $out"
    cd macOS/Benchmarks
    cargo codspeed build --locked -m walltime --bench vector
    # Keep unrelated environment variables out of the profiler's metadata.
    env -i PATH="$PATH" HOME="$HOME" TMPDIR="$TMPDIR" RUSTUP_HOME="$RUSTUP_HOME" \
        RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN" CARGO_HOME="$CARGO_HOME" CARGO_NET_OFFLINE=true \
        "$runner" run --skip-upload --profile-folder "$out" -m walltime -- \
        cargo codspeed run -m walltime --bench vector
    # cargo-codspeed can exit 0 even if no structured benchmark was discovered.
    python3 -B - "$out" <<'PY'
import json
from pathlib import Path
import sys

root = Path(sys.argv[1])
records = [json.loads(path.read_text()) for path in (root / 'results').glob('*.json')]
benchmarks = [b for r in records if r['instrument']['type'] == 'walltime' for b in r['benchmarks']]
if len(benchmarks) != 1 or benchmarks[0]['name'] != 'rsp/vmudh-256':
    raise SystemExit('Missing or ambiguous CodSpeed measurement')
stats = benchmarks[0]['stats']
if stats['rounds'] < 2 or not 0 < stats['median_ns'] < float('inf'):
    raise SystemExit('Invalid VMUDH timing')
print('VMUDH 256-vector batch, median', stats['median_ns'], 'ns over', stats['rounds'], 'rounds')
PY
    exit
fi
if [[ ! -x "$tools/cargo-asm" || ! -x "$tools/cargo-llvm-cov" ]]; then
    echo "Run python3 -B macOS/Tools/setup.py rust-tools first." >&2
    exit 1
fi
case "${1:-}" in
    coverage)
        # SDL's build scripts require a path without spaces.
        export CARGO_TARGET_DIR="${TMPDIR%/}/cartello-$(pwd | cksum | cut -d' ' -f1)-coverage"
        export CARGO_LLVM_COV_TARGET_DIR="$CARGO_TARGET_DIR/instrumented"
        cargo llvm-cov --locked --lib --summary-only
        ;;
    assembly)
        export PATH="/opt/homebrew/opt/llvm/bin:$PATH"
        library=target/profile/Cartello.app/Contents/Frameworks/libcartello.dylib
        llvm-objdump -d --demangle "$library" | awk '
            /<cartello::device::rsp_vu_instructions::vmudh>:/ { found = active = 1 }
            /^$/ { active = 0 }
            active
            END { if (!found) exit 1 }
        '
        cd macOS/Benchmarks
        cargo asm --lib --no-color --simplify cartello_kernels::vmudh
        cargo asm --lib --no-color --mca --mca-arg=-mcpu=apple-m1 cartello_kernels::vmudh
        ;;
    *)
        echo "Usage: bash macOS/Tools/rust_checks.sh coverage|assembly|codspeed" >&2
        exit 1
        ;;
esac
