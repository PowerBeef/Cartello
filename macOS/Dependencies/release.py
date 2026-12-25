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
import local_checks as checks
from archive import ROOT, archive, fingerprint
from package import audit, core_record, require

TARGET = ROOT / "target"
APP = TARGET / "Cartello.app"
CONTENTS = APP / "Contents"
ZIP = TARGET / "Cartello-macOS-arm64.zip"
SOURCE = TARGET / "Cartello-source.zip"
EVIDENCE = TARGET / "qualification.json"
CONFIG = checks.HOME / "config.json"
REPO = "PowerBeef/Cartello"
PACKAGES = (ZIP.name, SOURCE.name, sparkle.FEED)
ASSETS = tuple(name + suffix for name in PACKAGES for suffix in ("", ".sha256"))


def load_settings():
    """Only trusted, explicit release operations read settings outside the checkout."""
    if not CONFIG.exists():
        return
    require(not CONFIG.is_symlink() and CONFIG.is_file() and CONFIG.stat().st_uid == os.getuid()
            and CONFIG.stat().st_mode & 0o077 == 0, "Use a private, owner-only release config (chmod 600)")
    settings = json.loads(CONFIG.read_text())
    profiles = {"CARTELLO_NOTARY_PROFILE", "CARTELLO_ASC_PROFILE"}
    allowed = profiles | {"CARTELLO_SPARKLE_PUBLIC_KEY", "CARTELLO_PREVIOUS_APP", "SIGN_IDENTITY"}
    require(isinstance(settings, dict) and set(settings) <= allowed and
            all(isinstance(v, str) and v.strip() for v in settings.values()), "Invalid release configuration")
    # A shell override selects a provider, even if the stored default uses the other one.
    if profiles.intersection(os.environ):
        for name in profiles:
            settings.pop(name, None)
    for name, value in settings.items():
        os.environ.setdefault(name, value)


def previous_app(path=None):
    previous = path or Path(os.getenv("CARTELLO_PREVIOUS_APP", ""))
    require(previous.is_absolute() and previous.is_dir() and not previous.resolve().is_relative_to(TARGET.resolve()),
            "Supply a trusted pre-signing reference outside target via --previous or CARTELLO_PREVIOUS_APP")
    command("codesign", "--verify", "--deep", "--strict", previous)
    info = plistlib.loads((previous / "Contents/Info.plist").read_bytes())
    require(info["CFBundleIdentifier"] == sparkle.IDENTIFIER, "Expected a public Cartello reference")
    require(info.get("SUPublicEDKey") == sparkle.validate_key(os.getenv("CARTELLO_SPARKLE_PUBLIC_KEY")),
            "Previous app uses a different update key")
    return previous


def signing_settings():
    identity = os.environ.get("SIGN_IDENTITY")
    profile = os.environ.get("CARTELLO_NOTARY_PROFILE")
    asc_profile = os.environ.get("CARTELLO_ASC_PROFILE")
    require(identity and identity != "-", "Set SIGN_IDENTITY to a Developer ID Application identity")
    require(bool(profile) != bool(asc_profile), "Set exactly one of CARTELLO_NOTARY_PROFILE and CARTELLO_ASC_PROFILE")
    return identity, profile, asc_profile


def doctor():
    checks.mac_environment()
    previous = previous_app()
    identity, _, asc = signing_settings()
    matches = [line for line in output("security", "find-identity", "-v", "-p", "codesigning").splitlines()
               if "Developer ID Application:" in line and identity in line]
    require(len(matches) == 1, "Select one valid Developer ID Application identity")
    for tool in ["gh", "cargo", "spirv-val", "xcrun", *(["asc"] if asc else [])]:
        require(shutil.which(tool), "Install " + tool)
    if not asc:
        output("xcrun", "--find", "notarytool")
    print(output(checks.audit_tool(), "audit", "--version"))
    print("Local release settings, reference", previous.name, "and Developer ID found.")
    print("Key access and Apple submission are checked during distribution.")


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


def local_native(graphical, previous=None):
    checks.native_build()
    verify_build()
    if graphical:
        checks.graphics(previous)


def qualify(previous, tag, build):
    check_tag(tag, build)
    previous = previous_app(previous)
    info = plistlib.loads((previous / "Contents/Info.plist").read_bytes())
    require(int(build) > int(info["CFBundleVersion"]), "Increase the build number from the prior release")
    require(tuple(map(int, version().split("."))) > tuple(map(int, info["CFBundleShortVersionString"].split("."))),
            "Increase the version from the prior release")
    require(not (checks.HOME / tag / build).exists(), "Use a fresh release build number")
    os.environ["CARTELLO_BUILD_NUMBER"] = build
    checks.mac_environment()
    checks.portable()
    rustsec = checks.rustsec()
    checks.build()
    local_native(True, previous)
    check_tag(tag, build)
    evidence = verify_build(build)
    source_archive()
    evidence["source"] = fingerprint(SOURCE)
    evidence["rustsec"] = rustsec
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
    saved = json.loads(EVIDENCE.read_text())
    initial = saved.pop("rustsec", None)
    require(evidence == saved and initial, "Qualify this exact candidate first")
    identity, profile, asc_profile = signing_settings()
    private = checks.HOME / tag / build
    require(not private.exists(), "Use a fresh release build number")
    # Refresh again even if qualification ran on a previous day.
    fresh = checks.rustsec()
    require(fresh["files"] == initial["files"], "Dependency locks changed since qualification")
    check_tag(tag, build)
    base = ["codesign", "--force", "--timestamp", "--options", "runtime", "-s", identity]
    info = plistlib.loads((CONTENTS / "Info.plist").read_bytes())
    with TemporaryDirectory() as temp:
        sparkle.prepare(Path(temp))
        sparkle.check_signer(Path(temp), info)
    private.mkdir(mode=0o700, parents=True, exist_ok=False)
    # Direct state tests need the developer player. A signed child inherits the library sandbox.
    reference = private / "Compatibility" / APP.name
    reference.parent.mkdir(mode=0o700)
    command("ditto", APP, reference)
    command("codesign", "--verify", "--deep", "--strict", reference)
    (private / "rustsec.json").write_text(json.dumps(fresh, indent=2) + "\n")
    shutil.copyfile(EVIDENCE, private / EVIDENCE.name)
    for uuid in evidence["symbols"].values():
        bundle = uuid + ".dSYM"
        shutil.copytree(TARGET / "Symbols" / bundle, private / bundle)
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
    published = private / "Distribution"
    published.mkdir(mode=0o700)
    for name in ASSETS:
        shutil.copyfile(TARGET / name, published / name)
    digests = verify_assets(published)
    (private / "verified.json").write_text(json.dumps(digests, indent=2) + "\n")
    print("Verified stapled app. Retain the private symbols, save reference, checks and notary log.")


def verify_assets(folder):
    require({p.name for p in folder.iterdir()} == set(ASSETS), "Expected exactly six public files")
    require(all((folder / name).is_file() and not (folder / name).is_symlink() for name in ASSETS),
            "Unexpected link or non-file in the release")
    digests = {name: fingerprint(folder / name) for name in ASSETS}
    for name in PACKAGES:
        require((folder / (name + ".sha256")).read_text() == digests[name] + "  " + name + "\n",
                "Invalid checksum for " + name)
    return digests


def draft(tag, build):
    """Upload only the accepted distribution to an unpublished, versioned GitHub draft."""
    check_tag(tag, build)
    private = checks.HOME / tag / build
    folder = private / "Distribution"
    evidence = json.loads((private / EVIDENCE.name).read_text())
    verified = json.loads((private / "verified.json").read_text())
    require(verified == verify_assets(folder) and verified[SOURCE.name] == evidence["source"]
            and evidence["commit"] == output("git", "rev-parse", "HEAD") and evidence["build"] == build,
            "Distribution no longer matches this qualified tag and build")
    require(json.loads((private / "notary-log.json").read_text())["status"] == "Accepted",
            "Missing Apple acceptance")
    ref = "refs/tags/" + tag
    refs = output("git", "ls-remote", f"https://github.com/{REPO}.git", ref, ref + "^{}")
    remote = {name: commit for commit, name in (line.split() for line in refs.splitlines())}
    require(remote.get(ref + "^{}", remote.get(ref)) == evidence["commit"], "Push the reviewed tag first")
    gh = ["gh", "release"]
    command(*gh, "create", tag, "--repo", REPO, "--verify-tag", "--draft", "--generate-notes",
            "--title", "Cartello " + version(), *(folder / name for name in ASSETS))
    with TemporaryDirectory() as temp:
        command(*gh, "download", tag, "--repo", REPO, "--dir", temp)
        require(verify_assets(Path(temp)) == verified, "Downloaded draft differs from the local release")
    print("Downloaded draft matches. Review the release notes and approve publication separately.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="operation", required=True)
    for action, description in {
        "portable": "Rust formatting and portable Python tests",
        "build": "Check the public dependency tree, Swift, Clippy and public unit tests",
        "toolchain": "Compare the Rust pin with the stable channel without changing it",
        "audit": "Refresh RustSec and check both lockfiles",
        "native": "Build both variants, check the public archive and run synthetic graphics tests",
        "all": "Run portable, audit, build and native checks locally",
        "endurance": "Measure pacing and 108,000 fields per driver using the existing internal build",
        "check": "Verify the existing public app and symbols",
        "doctor": "Check local release settings and installed tools without signing",
        "qualify": "Test a clean release tag, including save compatibility",
        "distribute": "Sign the qualified app, submit to Apple and verify the stapled archive",
        "draft": "Upload and verify six files in an unpublished GitHub draft",
    }.items():
        options = sub.add_parser(action, help=description)
        if action in ("qualify", "distribute", "draft"):
            options.add_argument("--tag", required=True)
            options.add_argument("--build", required=True)
        if action == "qualify":
            options.add_argument("--previous", type=Path)
        if action == "native":
            options.add_argument("--no-graphics", action="store_true", help="Skip desktop tests")
    args = parser.parse_args()
    op = args.operation
    if op in ("doctor", "qualify", "distribute"):
        load_settings()
    if op == "doctor":
        doctor()
    elif op == "toolchain":
        checks.toolchain()
    elif op == "check":
        print(json.dumps(verify_build(), indent=2))
    elif op == "qualify":
        qualify(args.previous, args.tag, args.build)
    elif op == "distribute":
        distribute(args.tag, args.build)
    elif op == "draft":
        draft(args.tag, args.build)
    elif op == "endurance":
        checks.mac_environment()
        verify_build()
        checks.endurance()
    else:
        if op in ("portable", "native", "all"):
            checks.portable()
        if op in ("audit", "all"):
            print(json.dumps(checks.rustsec(), indent=2))
        if op in ("build", "native", "all"):
            checks.mac_environment()
        if op in ("build", "all"):
            checks.build()
        if op == "build":
            checks.run("./macOS/build.sh", "test")
        if op in ("native", "all"):
            local_native(op == "all" or not args.no_graphics)


if __name__ == "__main__":
    main()
