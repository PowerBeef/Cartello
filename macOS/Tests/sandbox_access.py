"""Exercise real Launch Services grants, relaunch and the inherited player on a logged-in Mac."""
from pathlib import Path
import os
import plistlib
import shutil
import subprocess
import tempfile
import uuid

from smoke import video_test

ROOT = Path(__file__).resolve().parents[2]


def run(*args):
    subprocess.run(args, cwd=ROOT, check=True, timeout=110)


def main():
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        app = root / "AccessProbe.app"
        shutil.copytree(ROOT / "target/Cartello.app", app, symlinks=True)
        contents = app / "Contents"
        info = contents / "Info.plist"
        plist = plistlib.loads(info.read_bytes())
        plist.update(CFBundleIdentifier="org.local.cartello.probe" + uuid.uuid4().hex,
                     CFBundleDisplayName="Cartello test", CFBundleName="AccessProbe", LSUIElement=True)
        info.write_bytes(plistlib.dumps(plist))
        sources = sorted((ROOT / "macOS/Shared").glob("*.swift"))
        sources += [ROOT / f"macOS/App/{name}.swift" for name in
                    ("Library", "LibraryLayout", "ROMAccess", "FlashcartCatalog", "CoverArt")]
        run("xcrun", "swiftc", "-swift-version", "6", "-target", "arm64-apple-macos27.0",
            "-module-cache-path", "target/Modules", *sources, "macOS/Tests/Sandbox/Probe.swift",
            "-o", contents / "MacOS/Cartello")
        # Hardened library validation needs a common Team ID. Use an explicit
        # local identity for that test. Ad hoc runs test the sandbox alone.
        identity = os.getenv("CARTELLO_PROBE_IDENTITY", "-")
        flags = ["--options", "runtime", "--timestamp=none"] if identity != "-" else []
        for lib in sorted((contents / "Frameworks").glob("*.dylib")):
            run("codesign", "-fs", identity, *flags, lib)
        if identity != "-":
            import sys
            sys.path.insert(0, str(ROOT / "macOS/Dependencies"))
            import sparkle
            sparkle.sign_framework(contents / sparkle.FRAMEWORK, ["codesign", "-fs", identity, *flags])
        for subject, entitlement in [(contents / "MacOS/CartelloPlayer", "child"), (app, "prod")]:
            run("codesign", "-fs", identity, *flags, "--entitlements",
                f"data/macos/entitlements_{entitlement}.plist", subject)
        run("codesign", "--verify", "--strict", "--deep", app)
        folder = root / "Fixture folder"
        folder.mkdir()
        game = root / "Synthetic.z64"
        data = bytearray(video_test(fill=True))
        data[0x10:0x18] = bytes.fromhex("02B1538F C94B88D0")
        data[0x3b:0x3f] = b"NFXE"
        game.write_bytes(data)
        member = root / "First.n64"
        member.write_bytes(data)
        second = root / "Other.bin"
        second.write_bytes(video_test())
        for ext, fmt in [("zip", "zip"), ("7z", "7zip")]:
            run("/usr/bin/tar", "--format", fmt, "-cf", folder / ("Game." + ext), "-C", root, member.name, second.name)
        for phase in ("import", "restore", "renamed", "renewed"):
            if phase == "renamed":
                game.rename(root / "Renamed.z64")
                folder.rename(root / "Moved folder")
            args = [game, folder] if phase == "import" else ["--args", "--restore"]
            log = root / (phase + ".txt")
            log.touch()
            run("open", "-W", "-g", "-n", "--stdout", log, "--stderr", root / (phase + ".err"),
                "-a", app, *args)
            if "Probe ok" not in log.read_text():
                raise SystemExit(phase + " failed. " + log.read_text()[-500:])
            print("Sandbox", phase, "passed", flush=True)


if __name__ == "__main__":
    main()
