"""Run a signed synthetic ROM fixture under XPC and inherited player sandboxes."""

from pathlib import Path
import plistlib
import shutil
import subprocess
from tempfile import TemporaryDirectory
import uuid

from native_execution import bundle, run, ROOT
import native_player as worker


def check(exe, tools):
    pad = worker.poll_script(worker.FIELDS)
    rom = worker.cartridge(worker.raster.guest("vi-chain"))
    frames = bytearray()
    events, raw = worker.capture(tools, rom, pad, 8, 2, "vi-chain", False, frames)
    expected = {
        "surface.bin": worker.sha(raw),
        "filtered.bin": worker.sha(frames),
        "behavior.txt": worker.sha(("\n".join(events) + "\n").encode()),
    }
    with TemporaryDirectory() as name:
        root = Path(name)
        host = root / "Launcher"
        run(
            "xcrun",
            "swiftc",
            "-swift-version",
            "6",
            "-target",
            "arm64-apple-macos27.0",
            "-module-cache-path",
            "target/Modules",
            "macOS/Tests/Sandbox/Native.swift",
            "-o",
            host,
        )
        for enabled in (True, False):
            key = "org.local.cartello.nativeprobe." + uuid.uuid4().hex
            app = root / (key + ".app")
            parent = bundle(app, "Launcher", key, False)
            service = app / "Contents/XPCServices" / (key + ".Machine.xpc")
            if enabled:
                child = bundle(service, "Machine", key + ".Machine", True)
                run(
                    "xcrun",
                    "clang",
                    "-O2",
                    "-arch",
                    "arm64",
                    "-mmacosx-version-min=27.0",
                    "-fobjc-arc",
                    "-framework",
                    "Foundation",
                    "macOS/Native/probe.m",
                    "-o",
                    parent,
                )
            else:
                child = parent.with_name("CartelloPlayer")
                shutil.copy2(host, parent)
            shutil.copy2(exe, child)
            resources = (service if enabled else app) / "Contents/Resources"
            resources.mkdir()
            shutil.copy2(exe.parent / "probe.metallib", resources)
            (resources / "test.z64").write_bytes(rom)
            (resources / "pad.bin").write_bytes(pad)
            (resources / "expected.txt").write_text(
                "".join(expected[k] + "\n" for k in ["behavior.txt", "surface.bin", "filtered.bin"])
            )
            inherited = plistlib.loads((ROOT / "data/macos/entitlements_child.plist").read_bytes())
            if enabled:
                del inherited["com.apple.security.inherit"]
                inherited.update(
                    {
                        "com.apple.security.cs.allow-jit": True,
                        "com.apple.security.cs.jit-write-allowlist": True,
                    }
                )
            for subject, rights in [
                (service if enabled else child, inherited),
                (app, {"com.apple.security.app-sandbox": True}),
            ]:
                ent = root / "rights.plist"
                ent.write_bytes(plistlib.dumps(rights))
                run(
                    "codesign",
                    "--force",
                    "--options",
                    "runtime",
                    "--timestamp=none",
                    "--sign",
                    "-",
                    "--entitlements",
                    ent,
                    subject,
                )
                actual = subprocess.check_output(
                    ["codesign", "-d", "--entitlements", "-", "--xml", subject]
                )
                if plistlib.loads(actual) != rights:
                    raise ValueError("Unexpected sandbox or executable memory rights")
            run("codesign", "--verify", "--strict", "--deep", app)
            result = subprocess.run([parent], capture_output=True, text=True, timeout=75)
            if result.returncode:
                raise ValueError(
                    f"Sandbox status {result.returncode}, {result.stdout[-180:]} {result.stderr[-280:]}"
                )
            if enabled:
                print("XPC player, 90 ares fields passed JIT", expected["filtered.bin"], flush=True)
                continue
            output = result.stdout
            records = output.splitlines()
            observed = {
                name: value
                for tag, name, value in (line.split() for line in records if line.startswith("CHECK "))
            }
            if expected != observed or records.count("MISSING rejected") != 1:
                raise ValueError(f"Incomplete sandbox run {records[-6:]}")
            (row,) = [line for line in records if line.startswith("NATIVE ")]
            native = list(map(int, row.split()[1:]))
            if (
                native[3] != 1
                or native[-1] != 1
                or any(native[k] for k in (0, 1, 7, 8))
                or records.count("EXECUTION scalar fallback") != 1
            ):
                raise ValueError(f"Unexpected sandbox execution {row}")
            print(
                "Inherited player, missing launch, 90 ares fields passed scalar",
                expected["filtered.bin"],
                flush=True,
            )


if __name__ == "__main__":
    with TemporaryDirectory() as work:
        check(worker.build(Path(work)), worker.reference())
