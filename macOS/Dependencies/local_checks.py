"""On-demand Cartello checks. No credentials, ROM directory or result uploads."""
from pathlib import Path
import json
import os
import platform
import shutil
import subprocess
import sys
import tomllib
from tempfile import TemporaryDirectory, mkdtemp

import sparkle
from archive import ROOT, archive, fingerprint
from package import require

HOME = Path.home() / "Library/Developer/Cartello Releases"
LOCKS = ("Cargo.lock", "macOS/Benchmarks/Cargo.lock")
RUSTSEC = "https://github.com/RustSec/advisory-db.git"
EXCLUDED = {"heapless", "chrono", "slint", "clap", "winresource", "mimalloc", "ggrs",
            "matchbox_socket", "reqwest", "discord-rich-presence", "tokio"}


def run(*args):
    print("+", *args, flush=True)
    subprocess.run(args, cwd=ROOT, check=True)


def read(*args, **kwargs):
    return subprocess.check_output(args, cwd=ROOT, text=True, **kwargs).strip()


def python(*args):
    run(sys.executable, "-B", *args)


def portable():
    run("cargo", "fmt", "--all", "--", "--check")
    run("xcrun", "swift-format", "lint", "--strict", "--recursive", "macOS")
    python("-m", "unittest", "discover", "-s", "macOS/Tests")


def toolchain():
    """Compare the reviewed pin with Rust's stable channel without changing the checkout."""
    pin = tomllib.loads((ROOT / "rust-toolchain.toml").read_text())["toolchain"]["channel"]
    manifest = read("curl", "--proto", "=https", "--proto-redir", "=https", "-fsSL", "--retry", "2",
                    "--max-time", "45", "https://static.rust-lang.org/dist/channel-rust-stable.toml")
    stable = tomllib.loads(manifest)["pkg"]["rust"]["version"].split()[0]
    print("Pinned Rust", pin, "· stable", stable)
    if tuple(map(int, stable.split("."))) > tuple(map(int, pin.split("."))):
        print("A newer stable toolchain is available for separate review. The pin is unchanged.")


def audit_tool():
    tool = HOME / "Tools/bin/cargo-audit"
    executable = str(tool) if os.access(tool, os.X_OK) else shutil.which("cargo-audit")
    require(executable, "Install cargo-audit with cargo install cargo-audit --locked")
    return executable


def rustsec():
    """Check both locks against the same fresh checkout, including yanked crates."""
    tool = audit_tool()
    record = {"tool": read(tool, "audit", "--version"), "files": {}}
    with TemporaryDirectory() as temp:
        db = Path(temp) / "advisories"
        run("git", "clone", "--quiet", "--depth", "1", RUSTSEC, db)
        record["revision"] = read("git", "-C", db, "rev-parse", "HEAD")
        failed = []
        for lock in LOCKS:
            # Keep the checkout's local audit.toml and any ignore list out of release checks.
            result = subprocess.run([tool, "audit", "--no-fetch", "--db", db, "--file", ROOT / lock,
                                     "--json"], cwd=temp, text=True, stdout=subprocess.PIPE)
            if not result.stdout:
                raise SystemExit(f"RustSec failed to inspect {lock}")
            report = json.loads(result.stdout)
            require(not report["settings"]["ignore"] and report["database"]["advisory-count"] > 0
                    and report["lockfile"]["dependency-count"] > 0, "Invalid or filtered RustSec report")
            problems = report["vulnerabilities"]
            print(lock, report["lockfile"]["dependency-count"], "packages,", problems["count"],
                  "vulnerabilities", flush=True)
            for group in [problems["list"], *report["warnings"].values()]:
                for finding in group:
                    package = finding["package"]
                    print(" ", finding.get("kind", "vulnerability"), package["name"], package["version"],
                          (finding.get("advisory") or {}).get("id", ""), flush=True)
            if result.returncode or problems["found"] or problems["count"]:
                failed.append(lock)
            record["files"][lock] = fingerprint(ROOT / lock)
        require(not failed, "RustSec check failed for " + ", ".join(failed))
    return record


def mac_environment():
    require(platform.system() == "Darwin" and platform.machine() == "arm64", "Use an Apple silicon Mac")
    sdk = read("xcrun", "--sdk", "macosx", "--show-sdk-version")
    require(min(int(v.split(".")[0]) for v in (sdk, read("sw_vers", "-productVersion"))) >= 27,
            "Use macOS 27+ and its SDK")
    for name in ("RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS", "CARTELLO_DEV_SERVICES", "CARTELLO_PROFILE_BUILD"):
        os.environ.pop(name, None)
    os.environ["SDKROOT"] = read("xcrun", "--sdk", "macosx", "--show-sdk-path")
    os.environ["LIBCLANG_PATH"] = read("xcode-select", "-p") + "/Toolchains/XcodeDefault.xctoolchain/usr/lib"
    # Match build.sh. SDL's embedded pkg-config parser needs a path without spaces.
    key = read("cksum", input=f"{ROOT}\n").split()[0]
    os.environ["CARGO_TARGET_DIR"] = str(Path(os.environ["TMPDIR"]) / f"cartello-{key}-xcode")


def dependencies():
    """Reject optional or retired crates in the public dependency tree."""
    tree = read("cargo", "tree", "--locked", "--edges", "normal,build", "--prefix", "none")
    unexpected = EXCLUDED.intersection(row.split()[0] for row in tree.splitlines() if row.strip())
    require(not unexpected, "Unexpected public dependencies " + ", ".join(sorted(unexpected)))


def swift_types():
    shared, app, player = (sorted((ROOT / "macOS" / folder).glob("*.swift"))
                           for folder in ("Shared", "App", "Player"))
    run("xcrun", "swiftc", "-frontend", "-parse", *shared, *app, *player)
    swift = ["xcrun", "swiftc", "-swift-version", "6", "-target", "arm64-apple-macos27.0", "-typecheck"]
    with TemporaryDirectory() as temp:
        sparkle.prepare(Path(temp))
        run(*swift, "-F", temp, *shared, *app)
    run(*swift, "-import-objc-header", "macOS/Player/Core.h", *shared, *player)


def build():
    run("cargo", "build", "--locked", "--lib")
    dependencies()
    swift_types()
    for extra in ([], ["--all-features"]):
        run("cargo", "clippy", "--locked", "--lib", "--tests", *extra, "--", "-D", "warnings")


def native_build():
    run("cargo", "test", "--locked", "--manifest-path", "macOS/Benchmarks/Cargo.toml", "--test", "lanes")
    python("macOS/Dependencies/shaders.py", "--validate")
    for args in (["test"], [], ["internal", "test"], ["internal"], ["swift"], ["internal", "swift"]):
        run("./macOS/build.sh", *args)
    archive()


def results():
    lab = ROOT / "target/lab"
    lab.mkdir(parents=True, exist_ok=True)
    folder = Path(mkdtemp(prefix="native-", dir=lab))
    print("Local evidence", folder, flush=True)
    for path in ("Cartello-macOS-arm64.json", "internal/Cartello.app/Contents/Resources/core.json",
                 "vulkan/runtime/build.json"):
        shutil.copyfile(ROOT / "target" / path, folder / Path(path).name)
    return folder


def test(name, *args):
    python(f"macOS/Tests/{name}.py", *args)


def graphics():
    for case in ("updates", "invalid_inputs", "sandbox_access", "cheats", "save_reliability", "smoke"):
        test(case)
    test("smoke", "--internal", "--app", "target/internal/Cartello.app")
    test("save_compatibility")
    test("qualification")
    test("qualification", "--only", "isolation", "--app", "target/Cartello.app")
    for mode in ("validation", "metal"):
        test("qualification", "--only", mode)
    sample = results() / "synthetic.jsonl"
    test("graphics", "--fields", "180", "--output", sample)
    test("compare", "check-images", sample)


def endurance():
    folder = results()
    shared, cold, sustained = (folder / name for name in ("shared.jsonl", "cold.jsonl", "endurance.jsonl"))
    pacing = ["--timing", "--warmup", "1800", "--fields", "7200", "--iterations"]
    test("graphics", *pacing, "6", "--output", shared)
    test("graphics", *pacing, "4", "--fresh-cache", "--output", cold)
    test("timing", shared, cold)
    test("graphics", "--timing", "--fields", "108000", "--output", sustained)
    test("timing", sustained)
