"""Local qualification and explicit Developer ID distribution for a reviewed tag."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory
import tomllib

import sparkle
from archive import ROOT, archive, fingerprint
from package import audit, core_record, require

TARGET = ROOT / "target"
APP = TARGET / "Cartello.app"
CONTENTS = APP / "Contents"
ZIP = TARGET / "Cartello-macOS-arm64.zip"
SOURCE = TARGET / "Cartello-source.zip"
EVIDENCE = TARGET / "qualification.json"


def command(*args):
    subprocess.run(args, check=True, cwd=ROOT)


def output(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()


def version():
    return tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]


def check_tag(tag, build):
    require(tag == "v" + version() and re.fullmatch(r"v\d+\.\d+\.\d+", tag),
            "Tag must be v followed by the exact Cargo version")
    require(re.fullmatch(r"[1-9]\d*", build), "Specify a positive build number")
    require(not output("git", "status", "--porcelain", "--ignore-submodules=none"),
            "Release requires a clean recursive checkout")
    require(output("git", "rev-parse", "HEAD") == output("git", "rev-parse", "refs/tags/" + tag + "^{commit}"),
            "Release tag must point to HEAD")
    require(all(line[0] == " " for line in subprocess.check_output(
        ["git", "submodule", "status", "--recursive"], cwd=ROOT, text=True).splitlines()),
        "Initialize the pinned submodules")


def verify_build(build=None):
    info = plistlib.loads((CONTENTS / "Info.plist").read_bytes())
    require(info["CFBundleShortVersionString"] == version(), "Bundle version mismatch")
    if build is not None:
        require(info["CFBundleVersion"] == build, "Bundle build number mismatch")
    require(info["CFBundleIdentifier"] == "io.github.powerbeef.cartello", "Wrong app")
    audit(CONTENTS, "user")
    command("codesign", "--verify", "--deep", "--strict", APP)
    record = json.loads((CONTENTS / "Resources/core.json").read_text())
    require(record == core_record(CONTENTS, "user"), "Rebuild the public core")
    symbols = {}
    for relative in ("MacOS/Cartello", "MacOS/CartelloPlayer", "Frameworks/libcartello.dylib"):
        image = CONTENTS / relative
        uuid = output("xcrun", "dwarfdump", "--uuid", image).split()[1]
        dsym = TARGET / "Symbols" / (uuid + ".dSYM")
        require(output("xcrun", "dwarfdump", "--uuid", dsym).split()[1] == uuid,
                "Missing or mismatched dSYM for " + image.name)
        symbols[image.name] = uuid
    return dict(commit=output("git", "rev-parse", "HEAD"), version=version(), build=info["CFBundleVersion"],
                symbols=symbols, signature=fingerprint(CONTENTS / "_CodeSignature/CodeResources"),
                images={p.name: fingerprint(p) for folder in ("Frameworks", "MacOS")
                        for p in (CONTENTS / folder).iterdir() if p.is_file()},
                updater={str(p.relative_to(CONTENTS)): fingerprint(p)
                         for p in (CONTENTS / sparkle.FRAMEWORK).rglob("*")
                         if p.is_file() and not p.is_symlink()})


def source_archive():
    # Only committed objects are eligible. GitHub's default ZIP omits submodule contents.
    with TemporaryDirectory(dir=TARGET) as temp:
        folder = Path(temp)
        source = folder / "Cartello"
        source.mkdir()
        modules = output("git", "ls-tree", "-r", "HEAD").splitlines()
        revisions = {"": output("git", "rev-parse", "HEAD")}
        for entry in modules:
            if entry.startswith("160000 "):
                meta, name = entry.split("\t")
                revisions[name] = meta.split()[2]
        require(set(revisions) == {"", "src/compat/sse2neon", "retroachievements/rcheevos"},
                "Review source archive submodules")
        for name, sha in revisions.items():
            tar = folder / "source.tar"
            command("git", "-C", ROOT / name, "archive", "--output", tar, sha)
            dest = source / name
            dest.mkdir(exist_ok=True, parents=True)
            command("tar", "-xf", tar, "-C", dest)
        (source / "REVISION.json").write_text(json.dumps(revisions, indent=2) + "\n")
        for required in ("Cargo.lock", "macOS/build.sh", "macOS/Dependencies/Vulkan.lock.json",
                         "src/compat/sse2neon/sse2neon.h", "retroachievements/rcheevos/LICENSE"):
            require((source / required).is_file(), "Missing source input " + required)
        out = folder / SOURCE.name
        command("ditto", "-c", "-k", "--norsrc", "--noextattr", "--keepParent", source, out)
        out.replace(SOURCE)
    SOURCE.with_suffix(".zip.sha256").write_text(fingerprint(SOURCE) + "  " + SOURCE.name + "\n")


def qualify(previous, tag, build):
    check_tag(tag, build)
    require(previous.is_absolute() and previous.is_dir() and previous.resolve() != APP.resolve(),
            "Supply a separate trusted previous app with an absolute path")
    command("codesign", "--verify", "--deep", "--strict", previous)
    sparkle.validate_key(os.getenv("CARTELLO_SPARKLE_PUBLIC_KEY"))
    os.environ["CARTELLO_BUILD_NUMBER"] = build
    command("cargo", "fmt", "--all", "--", "--check")
    command("python3", "-B", "-m", "unittest", "discover", "-s", "macOS/Tests")
    command("python3", "-B", "macOS/Dependencies/shaders.py", "--validate")
    for args in (["test"], [], ["internal", "test"], ["internal"]):
        command("./macOS/build.sh", *args)
    for test in (["updates.py"], ["invalid_inputs.py"], ["sandbox_access.py"], ["cheats.py"], ["save_reliability.py"], ["smoke.py"], ["smoke.py", "--internal", "--app", "target/internal/Cartello.app"],
                 ["save_compatibility.py", "--previous", previous], ["qualification.py"],
                 ["qualification.py", "--only", "isolation", "--app", APP],
                 ["qualification.py", "--only", "validation"], ["qualification.py", "--only", "metal"]):
        command("python3", "-B", "macOS/Tests/" + test[0], *test[1:])
    archive()
    check_tag(tag, build)
    evidence = verify_build(build)
    source_archive()
    evidence["source"] = fingerprint(SOURCE)
    EVIDENCE.write_text(json.dumps(evidence, indent=2) + "\n")


def notarize(private, profile, asc_profile):
    """Submit the signed archive using one explicit local credential provider."""
    if asc_profile:
        client = ["asc", "--profile", asc_profile, "notarization"]
        args = [*client, "submit", "--file", ZIP, "--wait", "--output", "json"]
    else:
        args = ["xcrun", "notarytool", "submit", ZIP, "--wait", "--keychain-profile", profile,
                "--output-format", "json"]
    result = output(*args)
    (private / "notarization.json").write_text(result + "\n")
    receipt = json.loads(result)
    log = private / "notary-log.json"
    if asc_profile:
        submission = receipt["data"]
        status = submission["attributes"]["status"]
        command(*client, "log", "--id", submission["id"], "--fetch", "--path", log)
    else:
        status = receipt["status"]
        command("xcrun", "notarytool", "log", receipt["id"], "--keychain-profile", profile, log)
    require(status == "Accepted", "Notarization failed. Review the private notary log.")
    record = json.loads(log.read_text())
    require(record["status"] == "Accepted" and record["sha256"].lower() == fingerprint(ZIP),
            "Apple's notarization log does not match the submitted archive")


def verify_entitlements(item, kind):
    # Without --xml codesign prints a human-readable dictionary on macOS 27.
    grants = subprocess.check_output(["codesign", "-d", "--entitlements", "-", "--xml", item])
    expected = (ROOT / f"data/macos/entitlements_{kind}.plist").read_bytes()
    require(plistlib.loads(grants) == plistlib.loads(expected), "Unexpected signed entitlements")


def distribute(tag, build):
    check_tag(tag, build)
    evidence = verify_build(build)
    evidence["source"] = fingerprint(SOURCE)
    require(evidence == json.loads(EVIDENCE.read_text()), "Qualify this exact candidate first")
    identity = os.environ.get("SIGN_IDENTITY")
    profile = os.environ.get("CARTELLO_NOTARY_PROFILE")
    asc_profile = os.environ.get("CARTELLO_ASC_PROFILE")
    require(identity and identity != "-", "Set SIGN_IDENTITY to a Developer ID Application identity")
    require(bool(profile) != bool(asc_profile), "Set exactly one of CARTELLO_NOTARY_PROFILE and CARTELLO_ASC_PROFILE")
    base = ["codesign", "--force", "--timestamp", "--options", "runtime", "-s", identity]
    info = plistlib.loads((CONTENTS / "Info.plist").read_bytes())
    with TemporaryDirectory() as temp:
        sparkle.prepare(Path(temp))
        sparkle.check_signer(Path(temp), info)
    sparkle.sign_framework(CONTENTS / sparkle.FRAMEWORK, base)
    for lib in sorted((CONTENTS / "Frameworks").glob("*.dylib")):
        command(*base, lib)
    (CONTENTS / "Resources/core.json").write_text(json.dumps(core_record(CONTENTS, "user"), indent=2))
    for item, kind in [(CONTENTS / "MacOS/CartelloPlayer", "child"), (APP, "prod")]:
        command(*base, "--entitlements", f"data/macos/entitlements_{kind}.plist", item)
    for item, kind in [(CONTENTS / "MacOS/CartelloPlayer", "child"), (APP, "prod")]:
        verify_entitlements(item, kind)
    command("codesign", "--verify", "--strict", "--deep", "-R=anchor apple generic and "
            "certificate leaf[field.1.2.840.113635.100.6.1.13] exists", APP)
    # Preserve the exact private symbols before submission. CI may clean the
    # checkout at the next run. Only the explicit distribute command writes here.
    private = Path.home() / "Library/Developer/Cartello Releases" / tag / build
    private.mkdir(mode=0o700, parents=True, exist_ok=False)
    shutil.copyfile(EVIDENCE, private / EVIDENCE.name)
    for uuid in evidence["symbols"].values():
        bundle = uuid + ".dSYM"
        shutil.copytree(TARGET / "Symbols" / bundle, private / bundle)
    archive()
    notarize(private, profile, asc_profile)
    command("xcrun", "stapler", "staple", APP)
    archive()
    with TemporaryDirectory(dir=TARGET) as temp:
        command("ditto", "-x", "-k", ZIP, temp)
        extracted = Path(temp) / APP.name
        command("codesign", "--verify", "--strict", "--deep", extracted)
        command("xcrun", "stapler", "validate", extracted)
        command("spctl", "--assess", "--type", "execute", "--verbose=4", extracted)
    require(ZIP.with_suffix(".zip.sha256").read_text() == fingerprint(ZIP) + "  " + ZIP.name + "\n",
            "Final checksum mismatch")
    # Only sign the final verified, stapled bytes. Never use the submission ZIP.
    with TemporaryDirectory() as temp:
        sparkle.prepare(Path(temp))
        sparkle.check_signer(Path(temp), info)
        notes = (ROOT / "macOS/UpdateNotes.txt").read_text().strip()
        sparkle.sign_feed(Path(temp), ZIP, version(), build, notes)
    feed = TARGET / sparkle.FEED
    feed.with_suffix(".xml.sha256").write_text(fingerprint(feed) + "  " + feed.name + "\n")
    shutil.copyfile(feed, private / feed.name)
    shutil.copyfile(ZIP.with_suffix(".json"), private / ZIP.with_suffix(".json").name)
    print("Verified stapled app. Keep the private symbols, qualification record and notary log.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="operation", required=True)
    sub.add_parser("check")
    for action in ("qualify", "distribute"):
        options = sub.add_parser(action)
        options.add_argument("--tag", required=True)
        options.add_argument("--build", required=True)
        if action == "qualify":
            options.add_argument("--previous", type=Path, required=True)
    args = parser.parse_args()
    if args.operation == "check":
        print(json.dumps(verify_build(), indent=2))
    elif args.operation == "qualify":
        qualify(args.previous, args.tag, args.build)
    else:
        distribute(args.tag, args.build)
