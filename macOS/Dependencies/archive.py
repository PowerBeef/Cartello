"""Create and re-verify a local app archive. No network, signing service or upload."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from zipfile import ZipFile

import sparkle
from package import audit, core_record, read, require

ROOT = Path(__file__).resolve().parents[2]


def fingerprint(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def archive():
    target = ROOT / "target"
    app = target / "Cartello.app"
    name = "Cartello-macOS-arm64"
    contents = app / "Contents"
    subprocess.run(["codesign", "--verify", "--deep", "--strict", app], check=True)
    record = core_record(contents, "user")
    require(record == json.loads((contents / "Resources/core.json").read_text()), "Rebuild this app first")
    audit(contents, "user")
    require({f.name for f in (contents / "MacOS").iterdir()} == {"Cartello", "CartelloPlayer"},
            "Unexpected file in the executable directory")
    private = {".z64", ".n64", ".v64", ".bin", ".zip", ".7z", ".sra", ".eep", ".mpk",
               ".fla", ".img", ".romsave", ".sav", ".dsym", ".png", ".jpg", ".jpeg",
               ".p12", ".key", ".mobileprovision", ".pem", ".ips", ".trace"}
    links = sparkle.allowed_links(contents)
    for path in app.rglob("*"):
        if path in links and path.is_symlink() and os.readlink(path) == links[path]:
            continue
        suffix = path.suffix.lower()
        require(not path.is_symlink() and suffix not in private and not suffix.startswith(".state")
                and path.name not in {"Library.json", "Library.access.json", "portable_data"},
                "Unexpected bundle content")
    with TemporaryDirectory(dir=target) as tmp:
        folder = Path(tmp)
        output = folder / (name + ".zip")
        # An AppleDouble ._cartello_kk.json sidecar would look like a second ICD
        # to the loader when expanded with a generic ZIP reader.
        subprocess.run(["ditto", "-c", "-k", "--norsrc", "--noextattr", "--keepParent", app, output],
                       check=True)
        with ZipFile(output) as package:
            require(package.testzip() is None, "Invalid ZIP checksum")
            require(not any(Path(p).name.startswith("._") for p in package.namelist()),
                    "Archive contains AppleDouble sidecars")
        subprocess.run(["ditto", "-x", "-k", output, folder / "Verify é"], check=True)
        moved = folder / "Verify é" / app.name
        subprocess.run(["codesign", "--verify", "--deep", "--strict", moved], check=True)
        audit(moved / "Contents", "user")
        binary_paths = sorted(p for sub in ("MacOS", "Frameworks") for p in (contents / sub).iterdir() if p.is_file())
        details = dict(revision=read("git", "-C", ROOT, "rev-parse", "HEAD").strip(),
                       local_changes=bool(read("git", "-C", ROOT, "status", "--porcelain")),
                       sdk=read("xcrun", "--show-sdk-version").strip(), xcode=read("xcodebuild", "-version").strip(),
                       rust=read("rustc", "--version").strip(), cargo_lock=fingerprint(ROOT / "Cargo.lock"),
                       core=record, binaries={p.name: fingerprint(p) for p in binary_paths},
                       archive=output.name, sha256=fingerprint(output))
        checksum = folder / (output.name + ".sha256")
        checksum.write_text(details["sha256"] + "  " + output.name + "\n")
        report = folder / (name + ".json")
        report.write_text(json.dumps(details, indent=2) + "\n")
        output.replace(target / output.name)
        report.replace(target / report.name)
        checksum.replace(target / checksum.name)
        print("Verified", target / output.name, details["sha256"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    archive()
