"""Build only the Metal ICD. No installation or changes to the host's Vulkan search paths."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
LOCK = Path(__file__).with_name("Vulkan.lock.json")
CONFIG = json.loads(LOCK.read_text())
CACHE = ROOT / "target/vulkan"
LLVM = Path("/opt/homebrew/opt/llvm")


def run(*args):
    subprocess.run(args, check=True)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def extract(url, digest, bottle=False):
    archive = CACHE / digest
    if not archive.exists():
        args = ["-H", "Authorization: Bearer QQ=="] if bottle else []
        run("curl", "-fLsS", "--retry", "3", *args, url, "-o", archive)
    with archive.open("rb") as f:
        if hashlib.file_digest(f, "sha256").hexdigest() != digest:
            raise SystemExit(f"Incorrect checksum for {archive}. Remove it before retrying.")
    run("tar", "-xf", archive)


def relocate(path, install_id, changes):
    path.chmod(0o755)
    args = ["install_name_tool", "-id", install_id]
    for old, new in changes:
        args += ["-change", old, new]
    run(*args, path)
    run("codesign", "-fs", "-", path)


def build(work):
    llvm_version = output(LLVM / "bin/llvm-config", "--version")
    if not llvm_version.startswith(CONFIG["llvm"] + "."):
        raise SystemExit('This recipe needs LLVM ' + CONFIG["llvm"] + '.x')
    mesa = "mesa-" + CONFIG["mesa"]
    extract(f"https://archive.mesa3d.org/{mesa}.tar.xz", CONFIG["mesaSHA256"])
    deps = {}
    for name, (version, digest) in CONFIG["arm64_golden_gate"].items():
        extract(f"https://ghcr.io/v2/homebrew/core/{name}/blobs/sha256:{digest}", digest, True)
        deps[name] = work / name / version

    # Relocate build-only bottles inside the temporary tree.
    pkg = work / "pkgconfig"
    pkg.mkdir()
    for name in ("libclc", "spirv-llvm-translator", "spirv-tools"):
        for pc in deps[name].glob("*/pkgconfig/*.pc"):
            text = pc.read_text().replace("@@HOMEBREW_CELLAR@@", str(work))
            text = text.replace("@@HOMEBREW_PREFIX@@/opt/libclc", str(deps["libclc"]))
            (pkg / pc.name).write_text(text)
    translator = deps["spirv-llvm-translator"] / "lib/libLLVMSPIRVLib.23.1.dylib"
    relocate(translator, str(translator), [
        ("@@HOMEBREW_PREFIX@@/opt/llvm/lib/libLLVM.23.1.dylib", str(LLVM / "lib/libLLVM.23.1.dylib"))])
    tools = deps["spirv-tools"] / "lib"
    for suffix in ("", "-opt", "-link"):
        lib = tools / f"libSPIRV-Tools{suffix}.dylib"
        relocate(lib, str(lib), [(f"@rpath/{other.name}", str(other))
                                 for other in tools.glob("libSPIRV-Tools*.dylib")])

    run("python3.14", "-m", "venv", "venv")
    run("venv/bin/pip", "install", "--no-cache-dir", *CONFIG["python"])
    os.environ.update(CC="/usr/bin/clang", CXX="/usr/bin/clang++", OBJC="/usr/bin/clang",
                      OBJCXX="/usr/bin/clang++", MACOSX_DEPLOYMENT_TARGET="27.0",
                      SDKROOT=output("xcrun", "--sdk", "macosx", "--show-sdk-path"),
                      PATH=f"{work}/venv/bin:{LLVM}/bin:" + os.environ["PATH"],
                      PKG_CONFIG_PATH=str(pkg))
    run("meson", "setup", "b", mesa, "--prefix=" + str(work / "stage"), "--buildtype=release",
        "-Dplatforms=macos", "-Dvulkan-drivers=kosmickrisp", "-Dgallium-drivers=",
        "-Dopengl=false", "-Dzstd=disabled", "-Dshared-llvm=enabled", "--prefer-static")
    run("meson", "compile", "-C", "b", "-j", os.getenv("CARGO_BUILD_JOBS", "5"))
    run("meson", "install", "-C", "b")

    # Keep only the runtime closure. Check the result again during app packaging.
    dest = CACHE / "runtime"
    dest.mkdir(exist_ok=True)
    driver = "libvulkan_kosmickrisp.dylib"
    spirv = "libSPIRV-Tools.dylib"
    for lib in [deps["vulkan-loader"] / "lib/libvulkan.1.dylib", tools / spirv,
                work / "stage/lib" / driver]:
        staged = dest / lib.name
        shutil.copyfile(lib, staged)
        relocate(staged, "@rpath/" + lib.name, [(str(tools / spirv), "@loader_path/" + spirv)]
                 if lib.name == driver else [])
    icd = json.loads(next(Path("stage/share/vulkan/icd.d").glob("kosmickrisp*.json")).read_text())
    icd["ICD"]["library_path"] = "../../../Frameworks/" + driver
    (dest / "cartello_kk.json").write_text(json.dumps(icd, indent=2) + "\n")
    licenses = dest / "Licenses"
    licenses.mkdir(exist_ok=True)
    shutil.copytree(Path(mesa) / "licenses", licenses / "Mesa", dirs_exist_ok=True)
    for name in ("vulkan-loader", "spirv-tools", "libclc"):
        for notice in deps[name].glob("LICENSE*"):
            if notice.is_file():
                shutil.copyfile(notice, licenses / f"{name}-{notice.name}")
    # Include upstream attribution for source files in the driver's build graph.
    notices = set()
    for item in json.loads(Path("b/compile_commands.json").read_text()):
        path = Path(item["directory"]) / item["file"]
        if path.is_file():
            for line in path.read_text(errors="replace").splitlines()[:32]:
                if "copyright" in line.lower() and any(c.isdigit() for c in line):
                    notices.add(line.strip(" /*\t"))
    (licenses / "Mesa-Copyright.txt").write_text("\n".join(sorted(notices)) + "\n")
    shutil.copyfile(LOCK, dest / LOCK.name)
    files = {p.name: hashlib.sha256(p.read_bytes()).hexdigest()
             for p in dest.iterdir() if p.is_file() and p.name != "build.json"}
    (dest / "build.json").write_text(json.dumps(dict(llvm=llvm_version, files=files,
        xcode=output("xcodebuild", "-version"), recipe=hashlib.sha256(Path(__file__).read_bytes()).hexdigest()), indent=2))
    print("Staged", dest)


if __name__ == "__main__":
    CACHE.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="cartello-mesa-", dir="/private/tmp") as temp:
        os.chdir(temp)
        build(Path(temp))
