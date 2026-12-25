"""Cross-driver state, cache, fault and image tests on original disposable fixtures."""
from pathlib import Path
import argparse
import io
import json
import os
import re
import shutil
import struct
import subprocess
import tempfile
import zipfile

from graphics import APP, DRIVERS, run
from smoke import video_test

FILL = struct.pack("<I", 0xf80107c1) * 38400
MUTATION = struct.pack("<I", 0x07c1f801) * 38400


def check(value, message):
    if not value:
        raise RuntimeError(message)


def initialize(root):
    root.mkdir(exist_ok=True)
    (root / ".cartello-test").touch()
    rom = root / "RDP test.z64"
    rom.write_bytes(video_test(fill=True))
    return rom


def state_matrix(app, root, small):
    game = initialize(root)
    extra = {"CARTELLO_TEST_4MB": "1"} if small else {}
    session = dict(app=app, game=game, root=root, fields=100, extra=extra, save=True)
    clean = {}
    for driver in DRIVERS:
        result = run(**session, driver=driver)
        state = next((root / "data/states").glob("*.state0"))
        with zipfile.ZipFile(state) as archive:
            entries = {name: archive.read(name) for name in archive.namelist()}
        data = entries["device"]
        check(data.count(FILL) == 1, "GPU fill mismatch")
        offset = data.index(FILL)
        check(data[offset-4:offset] == bytes(4) and data[offset+len(FILL):offset+len(FILL)+4] == bytes(4),
              "GPU fill overwrote guard pixels")
        # This synthetic pattern cannot be produced by the boot program. Its
        # survival in a second save distinguishes a real restore from an ACK.
        entries["device"] = data.replace(FILL, MUTATION)
        modified = io.BytesIO()
        with zipfile.ZipFile(modified, "w", compression=zipfile.ZIP_ZSTANDARD) as archive:
            for name, data in entries.items():
                archive.writestr(name, data)
        clean[driver] = (modified.getvalue(), entries["rdp_state"], result["images"])
        print("Created", driver, "state", root.name, flush=True)
    for stage in ("vi", "final"):
        # Stop before the save notification changes the overlay.
        expected = [x for x in clean["moltenvk"][2][stage] if x[0] == 60]
        actual = [x for x in clean["kosmickrisp"][2][stage] if x[0] == 60]
        check(expected and expected == actual, f"Driver mismatch for {stage}: {expected} vs {actual}")
    restored = []
    for start, (payload, rdp, _) in clean.items():
        for end in DRIVERS:
            state.write_bytes(payload)
            result = run(**session, driver=end, load=True)
            check(state.read_bytes() != payload, "Second save never completed")
            with zipfile.ZipFile(state) as archive:
                check(MUTATION in archive.read("device"), "State did not restore framebuffer")
                check(archive.read("rdp_state") == rdp, "RDP snapshot changed on restore")
            samples = [x for x in result["images"]["vi"] if x[0] == 60]
            check(samples and samples[0][3], "Missing restored VI image")
            restored.append(samples[0][-1])
            print(root.name, start, "→", end, "memory, RDP snapshot and VI OK", flush=True)
    check(len(set(restored)) == 1, "Different post-load VI hashes")


def isolation(app, root):
    game = initialize(root)
    local = root / "Moved é.app"
    shutil.copytree(app, local, symlinks=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", local], check=True)
    path = local / "Contents"
    helper = path / "MacOS/CartelloPlayer"
    manifest = path / "Resources/vulkan/icd.d/cartello_kk.json"
    original = manifest.read_bytes()
    variant = json.loads((path / "Resources/core.json").read_text())["variant"]
    check(variant in ("user", "internal"), "Use a public or internal release build")
    public = variant == "user"
    reference = path / "Frameworks/libMoltenVK.dylib"
    check(reference.exists() == (not public), "Unexpected driver inventory")
    env = dict(os.environ, CARTELLO_TEST_DATA=str(root), VK_DRIVER_FILES="/invalid", SDL_VULKAN_LIBRARY="/invalid")

    def rejected(driver, code):
        # A valid Swift settings object, so failures happen before game startup.
        options = dict(upscale=2, crt=False, vsync=True, widescreen=False, fullscreen=False,
                       integer_scaling=False, ssaa=False, overclock=False, rewind=False, volume=0,
                       players=1, deadzone=10, rumble=False, swapAB=False, keyboardOnly=True)
        args = [helper, game, json.dumps(options)]
        if driver is not None:
            args.append(driver)
        proc = subprocess.run(args, env=env,
                              capture_output=True, text=True, timeout=10)
        check(proc.returncode == code and "CARTELLO_V1 RUNNING" not in proc.stdout,
              f"Bad request not rejected cleanly: {proc.returncode} {proc.stdout[:150]}")

    rejected("unknown", 2)
    if public:
        rejected("moltenvk", 2)
    for name in ["libvulkan.1.dylib", "libvulkan_kosmickrisp.dylib", "libSPIRV-Tools.dylib"]:
        lib = path / "Frameworks" / name
        saved = lib.rename(lib.with_suffix(".missing"))
        rejected("kosmickrisp", 20)
        saved.rename(lib)
    for invalid in [b"{}", b"bad json", b'{"ICD":{"library_path":"/wrong.dylib"}}']:
        manifest.write_bytes(invalid)
        rejected("kosmickrisp", 20)
    manifest.unlink()
    rejected("kosmickrisp", 20)
    # Omitting the driver must still require a valid KosmicKrisp bundle.
    rejected(None, 20)
    check(not (root / "cache").exists(), "Failed startup populated a cache")
    reference_cache = root / "cache/moltenvk-pipelines.bin"
    safe = None
    if not public:
        result = run(local, game, "moltenvk", root, fields=75)
        check("import" in result["gpu"] or "copy" in result["gpu"], "Explicit reference failed")
        safe = reference_cache.read_bytes()
    manifest.write_bytes(original)
    cache = root / "cache/kosmickrisp-pipelines.bin"
    cache.parent.mkdir(exist_ok=True)
    for payload in (safe, b"corrupt cache"):
        if payload is None:
            continue
        cache.write_bytes(payload)
        result = run(local, game, "kosmickrisp", root, fields=75)
        check("discarded" in result["gpu"], "Unexpected cache reuse")
        if safe is not None:
            check(reference_cache.read_bytes() == safe, "Cache collision")
    result = run(local, game, "kosmickrisp", root, fields=75, legacy=True)
    check("import warm" in result["gpu"], "Default host import or cache reuse unavailable")
    check(result["allocator"] == "lean", "Expected smaller allocation blocks on KosmicKrisp")
    check(not result["profile"], "Profiling hooks active in a release player")
    print("Invalid requests, missing files, invalid manifests, default driver, caches and import OK", flush=True)
    def stored_files():
        return {p: (p.stat().st_mtime_ns, p.read_bytes()) for part in ("cache", "data")
                for p in (root / part).rglob("*") if p.is_file()}

    before = stored_files()
    for fault in [("surface", 22), ("identity", 21), ("storage", 21),
                  ("processor", 22), ("acquire", 22), ("present", 23)]:
        run(local, game, "kosmickrisp", root, fields=75, expected_fault=fault)
        check(stored_files() == before, f"Files changed on {fault[0]} failure")
    if public:
        check(not reference_cache.exists(), "Public player created a reference cache")
        print("Public player rejected MoltenVK and used only KosmicKrisp")
    print("Classified five startup failures and a runtime failure without rewriting data or caches")


def clipped(app, root):
    game = initialize(root)
    game.write_bytes(video_test(clipped32=True, pal=True, interlace=True))
    word = struct.pack("<I", 0x3699cbff)
    # Fill mode includes the last horizontal scissor pixel (interface.cpp,
    # mark_primitive). The bottom scissor is exclusive.
    row = bytes(16*4) + word*289 + bytes(15*4)
    expected = word + bytes(8*320*4 - 4) + row*224 + bytes(8*320*4)
    reference = None
    for driver in DRIVERS:
        for imported in (False, True):
            result = run(app, game, driver, root, fields=100, save=True,
                         extra={"PARALLEL_RDP_ALLOW_EXTERNAL_HOST": str(int(imported))})
            check(("import " if imported else "copy ") in result["gpu"], "Memory path mismatch")
            state = next((root / "data/states").glob("*.state0"))
            with zipfile.ZipFile(state) as archive:
                data = archive.read("device")
                check(data.count(expected) == 1, f"Scissor or CPU read mismatch for {driver} {imported}")
            state.unlink()
            images = [[x for x in result["images"][stage] if x[0] == 60] for stage in ("vi", "final")]
            check(all(images) and (reference is None or images == reference), "Interlaced image mismatch")
            reference = images
            print(driver, "import" if imported else "copy", "PAL interlace, RGBA32 and CPU read OK", flush=True)


def modes(app, root):
    game = initialize(root)
    for options in [dict(upscale=1, vsync=False), dict(upscale=2, crt=True, widescreen=True),
                    dict(upscale=4, ssaa=True, integer_scaling=True), dict(upscale=8)]:
        records = [run(app, game, driver, root, fields=85, options=options) for driver in DRIVERS]
        for stage in ("vi", "final"):
            a, b = ([x for x in record["images"][stage] if x[0] == 60] for record in records)
            check(a and a == b, f"{stage} mismatch at {options}: {a} vs {b}")
        print("Matching VI and output", options, flush=True)


def validation(app, root):
    game = initialize(root)
    prefix = Path(os.getenv("VVL_ROOT", "/opt/homebrew/opt/vulkan-validationlayers"))
    layer = "VkLayer_khronos_validation.json"
    data = json.loads((prefix / "share/vulkan/explicit_layer.d" / layer).read_text())
    data["layer"]["library_path"] = str((prefix / "lib/libVkLayer_khronos_validation.dylib").resolve())
    layers = root / "layers"
    layers.mkdir()
    (layers / layer).write_text(json.dumps(data))
    extra = dict(VK_LAYER_PATH=str(layers), VK_LOADER_LAYERS_ENABLE="VK_LAYER_KHRONOS_validation",
                 VK_KHRONOS_VALIDATION_VALIDATE_SYNC="true", VK_LOADER_DEBUG="error,warn,layer")
    for case in ("fill", "interlace"):
        if case == "interlace":
            game.write_bytes(video_test(clipped32=True, pal=True, interlace=True))
        options = {"ssaa": case == "interlace"}
        run(app, game, "kosmickrisp", root, fields=110, extra=extra, options=options, save=True)
        if case == "interlace":
            run(app, game, "kosmickrisp", root, fields=90, extra=extra, options=options, load=True)
        log = (root / "player.log").read_text()
        check("libVkLayer_khronos_validation" in log, "Validation layer was not loaded")
        print("Khronos synchronization validation passed on KosmicKrisp", case)


def metal_validation(app, root):
    game = initialize(root)
    # The global shader validator crashed during MTL4GPUDebugCommandBuffer
    # preCommit on macOS 27.3. Keep its heap instrumentation off in this lane.
    extra = dict(MTL_DEBUG_LAYER="1", MTL_SHADER_VALIDATION="0")
    run(app, game, "kosmickrisp", root, fields=90, extra=extra, timeout=90)
    messages = (root / "player.log").read_text(errors="replace")
    errors = [line for line in messages.splitlines() if re.search(
        r"validation.*(error|failure)|failed assertion|out.of.bounds|invalid resource access|GPU fault",
        line, re.I)]
    check(not errors, "Metal validation failure " + str(errors[:3])[:800])
    check(re.search("API Validation Enabled", messages, re.I),
          "Could not verify that Metal API validation was enabled")
    print("Metal API validation passed on KosmicKrisp")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, default=APP)
    parser.add_argument("--only", choices=["states", "isolation", "modes", "clipped", "validation", "metal"])
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as directory:
        base = Path(directory)
        if args.only == "metal":
            metal_validation(args.app, base / "metal")
        if args.only == "validation":
            validation(args.app, base / "validation")
        if args.only in (None, "states"):
            for small in (False, True):
                state_matrix(args.app, base / ("4MiB" if small else "8MiB"), small)
        if args.only in (None, "isolation"):
            isolation(args.app, base / "isolation")
        if args.only in (None, "modes"):
            modes(args.app, base / "modes")
        if args.only in (None, "clipped"):
            clipped(args.app, base / "clipped")
