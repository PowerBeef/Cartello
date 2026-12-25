"""Pinned Sparkle SDK, sandboxed installer and signed GitHub release feed."""
import argparse
import base64
from datetime import datetime, timezone
from email.utils import format_datetime
import hashlib
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
from tempfile import TemporaryDirectory
from xml.etree import ElementTree as ET

ROOT = Path(__file__).resolve().parents[2]
VERSION = "2.11.1"
DIGEST = "d1ab0b72bb04127d1bc3c530a65521a69399149c772d18937e4b5a18a73ade98"
IDENTIFIER = "io.github.powerbeef.cartello"
ACCOUNT = IDENTIFIER + ".updates"
RELEASES = "https://github.com/PowerBeef/Cartello/releases"
ARCHIVE = "Cartello-macOS-arm64.zip"
FEED = "appcast.xml"
NS = "http://www.andymatuschak.org/xml-namespaces/sparkle"
FRAMEWORK = Path("Frameworks/Sparkle.framework")
BINARIES = ("XPCServices/Installer.xpc/Contents/MacOS/Installer", "Autoupdate",
            "Updater.app/Contents/MacOS/Updater", "Sparkle")
SETTINGS = {
    "SUFeedURL": f"{RELEASES}/latest/download/{FEED}",
    "SUEnableInstallerLauncherService": True,
    "SUVerifyUpdateBeforeExtraction": True,
    "SURequireSignedFeed": True,
    "SURequireFeedBundleIdentifier": True,
    "SUAllowsPackageUpdates": False,
    "SUSignedFeedFailureExpirationInterval": 0,
    # Cartello schedules discovery only while the library is idle.
    "SUEnableAutomaticChecks": False,
    "SUAllowsAutomaticUpdates": False,
    "SUAutomaticallyUpdate": False,
    "SUSendProfileInfo": False,
}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def prepare(sdk):
    cache = ROOT / "target/sparkle" / VERSION
    cache.mkdir(exist_ok=True, parents=True)
    archive = cache / f"Sparkle-{VERSION}.tar.xz"
    if not archive.exists():
        with TemporaryDirectory(dir=cache) as temp:
            download = Path(temp) / archive.name
            url = f"https://github.com/sparkle-project/Sparkle/releases/download/{VERSION}/{archive.name}"
            subprocess.run(["curl", "--proto", "=https", "--proto-redir", "=https", "-fsSL",
                            "--retry", "3", url, "-o", download], check=True)
            require(hashlib.sha256(download.read_bytes()).hexdigest() == DIGEST, "Bad Sparkle download")
            download.replace(archive)
    # Always re-extract verified tools, including before Keychain access.
    data = archive.read_bytes()
    require(hashlib.sha256(data).hexdigest() == DIGEST, "Bad cached Sparkle archive")
    sdk.mkdir(parents=True, exist_ok=True)
    require(not any(sdk.iterdir()), "Use an empty Sparkle SDK directory")
    subprocess.run(["tar", "-xJf", "-", "-C", sdk, "./Sparkle.framework", "./LICENSE",
                    "./bin/sign_update", "./bin/generate_keys"], input=data, check=True)


def validate_key(key):
    require(isinstance(key, str) and re.fullmatch(r"[A-Za-z0-9+/]{43}=", key)
            and len(base64.b64decode(key, validate=True)) == 32, "Invalid Sparkle public key")
    return key


def sign_framework(framework, signing):
    version = framework / "Versions/B"
    for item in ("XPCServices/Installer.xpc", "Autoupdate", "Updater.app"):
        subprocess.run([*signing, version / item], check=True)
    subprocess.run([*signing, framework], check=True)


def embed(sdk, contents):
    prepare(sdk)
    dest = contents / FRAMEWORK
    # A Swift rebuild is staged in a disposable copy of the last bundle.
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(sdk / "Sparkle.framework", dest, symlinks=True,
                    ignore=shutil.ignore_patterns("Headers", "PrivateHeaders", "Modules", "Downloader.xpc"))
    for name in BINARIES:
        binary = dest / "Versions/B" / name
        subprocess.run(["lipo", binary, "-thin", "arm64", "-output", binary], check=True)
    sign_framework(dest, ["codesign", "-f", "-s", "-", "--options", "runtime"])
    shutil.copyfile(sdk / "LICENSE", contents / "Resources/Licenses/Sparkle.txt")
    plist = contents / "Info.plist"
    info = plistlib.loads(plist.read_bytes())
    info.update(SETTINGS)
    key = os.environ.get("CARTELLO_SPARKLE_PUBLIC_KEY")
    if key:
        info["SUPublicEDKey"] = validate_key(key)
    plist.write_bytes(plistlib.dumps(info))


def allowed_links(contents):
    framework = contents / FRAMEWORK
    if not framework.is_dir():
        return {}
    links = {framework / "Versions/Current": "B"}
    for name in ("Autoupdate", "Resources", "Sparkle", "Updater.app", "XPCServices"):
        links[framework / name] = "Versions/Current/" + name
    return links


def audit(contents, info):
    framework = contents / FRAMEWORK
    require(framework.is_dir() and not framework.is_symlink(), "Missing Sparkle framework")
    require(all(info.get(k) == v and type(info[k]) is type(v) for k, v in SETTINGS.items()),
            "Unsafe updater configuration")
    if "SUPublicEDKey" in info:
        validate_key(info["SUPublicEDKey"])
    links = {p: os.readlink(p) for p in framework.rglob("*") if p.is_symlink()}
    require(links == allowed_links(contents), "Unexpected Sparkle framework links")
    folder = framework / "Versions/B"
    plist = plistlib.loads((folder / "Resources/Info.plist").read_bytes())
    require(plist["CFBundleShortVersionString"] == VERSION, "Wrong Sparkle version")
    require({p.name for p in (folder / "XPCServices").iterdir()} == {"Installer.xpc"},
            "Unexpected update services")
    require(hashlib.sha256((contents / "Resources/Licenses/Sparkle.txt").read_bytes()).hexdigest()
            == "389a4e4e9a32f059775b13a06e25a591445ba229d2838d26dd3e7c0c45127cfe", "Wrong Sparkle license")
    for name in BINARIES:
        binary = folder / name
        require(subprocess.check_output(["lipo", "-archs", binary]).strip() == b"arm64",
                "Expected Apple silicon Sparkle helper")
    subprocess.run(["codesign", "--verify", "--strict", "--deep", framework], check=True)


def check_signer(sdk, info):
    public = validate_key(info.get("SUPublicEDKey"))
    signer = subprocess.check_output([sdk / "bin/generate_keys", "--account", ACCOUNT, "-p"],
                                     text=True).strip()
    require(public == signer, "Sparkle Keychain identity differs from the app's update key")


def feed_xml(version, build, size, signature, notes):
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) and re.fullmatch(r"[1-9][0-9]*", build),
            "Invalid stable update version")
    require(size > 0 and len(base64.b64decode(signature, validate=True)) == 64, "Invalid ZIP signature")
    ET.register_namespace("sparkle", NS)
    rss = ET.Element("rss", version="2.0")
    channel = ET.SubElement(rss, "channel")
    ET.SubElement(channel, "title").text = "Cartello for Mac"
    ET.SubElement(channel, f"{{{NS}}}bundleIdentifier").text = IDENTIFIER
    item = ET.SubElement(channel, "item")
    ET.SubElement(item, "title").text = f"Cartello {version}"
    ET.SubElement(item, "pubDate").text = format_datetime(datetime.now(timezone.utc), usegmt=True)
    ET.SubElement(item, "link").text = f"{RELEASES}/tag/v{version}"
    ET.SubElement(item, "description", {f"{{{NS}}}format": "plain-text"}).text = notes
    for name, value in (("version", build), ("shortVersionString", version), ("minimumSystemVersion", "27.0")):
        ET.SubElement(item, f"{{{NS}}}{name}").text = value
    ET.SubElement(item, "enclosure", {f"{{{NS}}}edSignature": signature,
                  "url": f"{RELEASES}/download/v{version}/{ARCHIVE}",
                  "length": str(size), "type": "application/octet-stream"})
    ET.indent(rss)
    return ET.tostring(rss, encoding="utf-8", xml_declaration=True)


def sign_feed(sdk, archive, version, build, notes):
    require(archive.name == ARCHIVE, "Unexpected Cartello update ZIP")
    tool = [sdk / "bin/sign_update", "--account", ACCOUNT]
    signature = subprocess.check_output([*tool, "-p", archive], text=True).strip()
    subprocess.run([*tool, "--verify", archive, signature], check=True)
    with TemporaryDirectory(dir=archive.parent) as temp:
        feed = Path(temp) / FEED
        feed.write_bytes(feed_xml(version, build, archive.stat().st_size, signature, notes))
        subprocess.run([*tool, feed], check=True)
        subprocess.run([*tool, "--verify", feed], check=True)
        feed.replace(archive.parent / FEED)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("operation", choices=["setup", "prepare", "embed"])
    parser.add_argument("paths", type=Path, nargs="*")
    args = parser.parse_args()
    if args.operation == "setup":
        with TemporaryDirectory() as tmp:
            prepare(Path(tmp))
            subprocess.run([Path(tmp) / "bin/generate_keys", "--account", ACCOUNT], check=True)
    elif args.operation == "prepare":
        prepare(*args.paths)
    else:
        embed(*args.paths)
