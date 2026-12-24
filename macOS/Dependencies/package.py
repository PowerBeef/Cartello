"""Stage only checked runtime files and audit the final arm64 Mach-O closure."""
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys

import notices

HERE = Path(__file__).resolve().parent
RUNTIME = HERE.parents[1] / "target/vulkan/runtime"
LIBS = {"libvulkan.1.dylib", "libvulkan_kosmickrisp.dylib", "libSPIRV-Tools.dylib"}
VARIANTS = {"user", "internal", "profile"}
MANIFEST = Path("Resources/vulkan/icd.d/cartello_kk.json")


def require(ok, message):
    if not ok:
        raise SystemExit(message)


def read(*cmd):
    return subprocess.check_output(cmd, text=True)


def core_record(contents, variant):
    # A Swift-only rebuild must use exactly the core this checkout produced.
    root = HERE.parents[1]
    inputs = [root / p for p in ("Cargo.toml", "Cargo.lock", "build.rs", "macOS/Player/Core.h",
                                 "macOS/Dependencies/shaders.py", "macOS/build.sh",
                                 ".cargo/config.toml", "data/cheats.json", "data/ui/RobotoMono-Regular.ttf")]
    services = variant == "internal" and os.getenv("CARTELLO_DEV_SERVICES") == "1"
    folders = ["src", "parallel-rdp"]
    if services:
        folders.append("retroachievements")
    for folder in folders:
        inputs.extend(p for p in (root / folder).rglob("*")
                      if p.suffix in {".c", ".h", ".cpp", ".hpp", ".rs", ".inl"} and p.is_file())
    digest = hashlib.sha256()
    for path in sorted(inputs):
        digest.update(str(path.relative_to(root)).encode() + b"\0")
        digest.update(hashlib.sha256(path.read_bytes()).digest())
    binary = contents / "Frameworks/libcartello.dylib"
    return dict(variant=variant, services=services, source=digest.hexdigest(),
                binary=hashlib.sha256(binary.read_bytes()).hexdigest())


def stage(contents):
    metadata = json.loads((RUNTIME / "build.json").read_text())
    require(metadata["recipe"] == hashlib.sha256((HERE / "prepare.py").read_bytes()).hexdigest()
            and (HERE / "Vulkan.lock.json").read_bytes() == (RUNTIME / "Vulkan.lock.json").read_bytes(),
            "Build recipe changed. Run python3 macOS/Dependencies/prepare.py")
    for name in LIBS | {"Vulkan.lock.json", "cartello_kk.json"}:
        require(hashlib.sha256((RUNTIME / name).read_bytes()).hexdigest() == metadata["files"][name],
                f"Invalid runtime checksum for {name}")
    for name in LIBS:
        shutil.copy2(RUNTIME / name, contents / "Frameworks" / name)
    (contents / MANIFEST).parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(RUNTIME / MANIFEST.name, contents / MANIFEST)
    for name in ("Vulkan.lock.json", "build.json"):
        shutil.copyfile(RUNTIME / name, contents / "Resources" / name)
    shutil.copytree(RUNTIME / "Licenses", contents / "Resources/Licenses")
    notices.apply(contents / "Resources/Licenses", check=False)


def audit(contents, variant):
    frameworks = contents / "Frameworks"
    require(variant in VARIANTS, "Unknown build variant")
    names = LIBS | {"libcartello.dylib"}
    identifier = "io.github.powerbeef.cartello"
    if variant == "user":
        require(not any("moltenvk" in p.name.lower() for p in contents.rglob("*")),
                "MoltenVK is reserved for internal builds")
    else:
        names.add("libMoltenVK.dylib")
        identifier += "." + variant
    info = plistlib.loads((contents / "Info.plist").read_bytes())
    require(info["CFBundleIdentifier"] == identifier, "Wrong app identifier")
    require(("CFBundleDocumentTypes" in info) == (variant == "user"), "Wrong file associations")
    record = json.loads((contents / "Resources/core.json").read_text())
    require(record["variant"] == variant, "Wrong core variant")
    require(not record["services"] or variant == "internal",
            "Developer services require the internal comparison build")
    require({p.name for p in frameworks.iterdir()} == names, "Unexpected framework inventory")
    # SDL itself embeds generic MoltenVK search paths. The per-driver cache
    # names identify the drivers actually compiled into our Rust allowlist.
    core = (frameworks / "libcartello.dylib").read_bytes()
    require(b"kosmickrisp-pipelines.bin" in core and
            (b"moltenvk-pipelines.bin" in core) == (variant != "user"),
            "Core driver selection does not match the build variant")
    if not record["services"]:
        # These paths belong exclusively to the optional clients. Check the
        # linked core as well as the feature stamp before packaging.
        for marker in (b"retroachievements.json", b"ice_config.json", b"CARTELLO_USB_BIND"):
            require(marker not in core, "Developer service found in offline core")
    if variant == "user":
        for name in ("Cartello", "CartelloPlayer"):
            require(b"moltenvk" not in (contents / "MacOS" / name).read_bytes().lower(),
                    f"Internal driver selection in public {name}")
    notices.apply(contents / "Resources/Licenses", check=True)
    require((contents / "Resources/LICENSE.txt").is_file(), "Missing license")
    require((contents / "Resources/Controller.svg").is_file(), "Missing controller artwork")
    for name in ("FrontCovers.json", "Licenses/CoverCredits.txt"):
        resource = contents / "Resources" / name
        source = HERE.parent / "Covers" / resource.name
        require(resource.is_file() and resource.read_bytes() == source.read_bytes(),
                "Missing or stale cover metadata: " + name)
    manifests = list((contents / "Resources/vulkan").rglob("*.json"))
    require(manifests == [contents / MANIFEST], "Wrong ICD inventory")
    for notice in ("Mesa-Copyright.txt", "vulkan-loader-LICENSE.txt", "spirv-tools-LICENSE", "libclc-LICENSE.TXT"):
        require((contents / "Resources/Licenses" / notice).stat().st_size > 0, "Missing " + notice)
    icd = json.loads(manifests[0].read_text())["ICD"]
    require(icd["library_path"] == "../../../Frameworks/libvulkan_kosmickrisp.dylib" and
            (manifests[0].parent / icd["library_path"]).resolve() ==
            frameworks.resolve() / "libvulkan_kosmickrisp.dylib", "Invalid ICD path")
    for name, symbol in [("libvulkan.1.dylib", "_vkGetInstanceProcAddr"),
                         ("libvulkan_kosmickrisp.dylib", "_vk_icdGetInstanceProcAddr")]:
        require(symbol in read("nm", "-gU", frameworks / name).split(), f"{symbol} missing")
    for path in [*(frameworks / n for n in names), contents / "MacOS/Cartello",
                 contents / "MacOS/CartelloPlayer"]:
        require(not path.is_symlink() and "arm64" in read("lipo", "-archs", path).split(),
                f"Unsafe or incompatible binary {path}")
        if variant == "user":
            binary = path.read_bytes()
            require(not any(token in binary for token in
                            (b"/Users/", b"/var/folders/", os.fsencode(HERE.parents[1]))),
                    f"Private build path in {path.name}")
        build = read("vtool", "-arch", "arm64", "-show-build", path)
        minos = re.search(r"minos (\d+)\.(\d+)", build)
        require(minos and tuple(map(int, minos.groups())) <= (27, 0), f"Unsupported minimum OS {path}")
        load = read("otool", "-arch", "arm64", "-l", path)
        require("LC_UUID" in load, f"Missing UUID in {path}")
        for rpath in re.findall(r"\bpath (.+) \(offset", load):
            require(rpath.startswith(("@executable_path/", "@loader_path/", "/usr/lib/swift")),
                    f"Unexpected rpath {rpath} in {path}")
        links = read("otool", "-arch", "arm64", "-L", path).splitlines()[1:]
        for line in links:
            dep = line.strip().split(" (compatibility")[0]
            if dep.startswith(("/System/Library/", "/usr/lib/", "@rpath/libswift")):
                continue
            expected = {"@rpath/" + path.name}
            if path.name == "CartelloPlayer":
                expected.add("@rpath/libcartello.dylib")
            if path.name == "libvulkan_kosmickrisp.dylib":
                expected.add("@loader_path/libSPIRV-Tools.dylib")
            require(dep in expected, f"Unexpected dependency {dep} in {path}")


if __name__ == "__main__":
    mode, root, variant = sys.argv[1:]
    require(variant in VARIANTS, "Unknown build variant")
    stamp = Path(root) / "Resources/core.json"
    if mode == "stage":
        stage(Path(root))
    elif mode == "record":
        stamp.write_text(json.dumps(core_record(Path(root), variant), indent=2))
    elif mode == "check":
        require(stamp.is_file() and json.loads(stamp.read_text()) == core_record(Path(root), variant),
                "Native core inputs or variant changed. Run a full macOS build.")
    elif mode == "audit":
        audit(Path(root), variant)
    else:
        raise SystemExit("Unknown packaging operation")
