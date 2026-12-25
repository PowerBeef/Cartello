"""Exercise Sparkle discovery on loopback. No Keychain, installer or public network request."""
import base64
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread
import uuid

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "macOS/Dependencies"))
import sparkle


def run(*args, data=None):
    return subprocess.check_output(args, cwd=ROOT, timeout=120, input=data).decode().strip()


def exercise(folder, server):
    sdk = folder / "SDK"
    sparkle.prepare(sdk)
    key = base64.b64encode(os.urandom(32))
    public = run("xcrun", "swift", "-module-cache-path", "target/Modules", "-e", """
        import CryptoKit
        import Foundation
        let seed = Data(base64Encoded: FileHandle.standardInput.readDataToEndOfFile())!
        print(try Curve25519.Signing.PrivateKey(rawRepresentation: seed).publicKey.rawRepresentation.base64EncodedString())
    """, data=key)
    bundle = folder / "UpdateProbe.app"
    contents = bundle / "Contents"
    exe = contents / "MacOS/UpdateProbe"
    exe.parent.mkdir(parents=True)
    (contents / "Resources").mkdir()
    source = ROOT / "target/Cartello.app/Contents"
    shutil.copytree(source / sparkle.FRAMEWORK, contents / sparkle.FRAMEWORK, symlinks=True)
    identifier = "org.local.cartello.update" + uuid.uuid4().hex
    info = plistlib.loads((source / "Info.plist").read_bytes())
    info.update(CFBundleIdentifier=identifier, CFBundleName="UpdateProbe", CFBundleExecutable=exe.name,
                CFBundleShortVersionString="1.0.0", CFBundleVersion="1", SUPublicEDKey=public,
                SUFeedURL=f"http://127.0.0.1:{server.server_port}/appcast.xml", LSUIElement=True,
                NSAppTransportSecurity={"NSAllowsLocalNetworking": True})
    info.pop("CFBundleDocumentTypes", None)
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    app_sources = ("Library", "LibraryLayout", "ROMAccess", "CoverArt", "FlashcartCatalog",
                   "SoftwareUpdates", "UpdatePolicy")
    run("xcrun", "swiftc", "-swift-version", "6", "-target", "arm64-apple-macos27.0",
        "-module-cache-path", "target/Modules", "-F", sdk, "-framework", "Sparkle",
        "-Xlinker", "-rpath", "-Xlinker", "@executable_path/../Frameworks",
        *sorted((ROOT / "macOS/Shared").glob("*.swift")),
        *(ROOT / f"macOS/App/{name}.swift" for name in app_sources),
        ROOT / "macOS/Tests/Updates/Probe.swift", "-o", exe)
    run("codesign", "-fs", "-", bundle)

    def sign(*args):
        return run(sdk / "bin/sign_update", "--ed-key-file", "-", *args, data=key)

    archive = folder / sparkle.ARCHIVE
    archive.write_bytes(b"Fixture only. Not served.")
    signature = sign("-p", archive)
    sign("--verify", archive, signature)
    feed = folder / "web/appcast.xml"
    for case in ("new", "current", "tampered", "wrong-app"):
        version, build = ("1.0.0", "1") if case == "current" else ("1.0.1", "9")
        xml = sparkle.feed_xml(version, build, archive.stat().st_size, signature, "Test & verify")
        if case != "wrong-app":
            xml = xml.replace(sparkle.IDENTIFIER.encode(), identifier.encode())
        feed.write_bytes(xml)
        sign(feed)
        sign("--verify", feed)
        if case == "tampered":
            feed.write_bytes(feed.read_bytes().replace(b"Test", b"Edited"))
        run(exe, case)
        print("Verified update feed", case, flush=True)


if __name__ == "__main__":
    with TemporaryDirectory() as temp:
        root = Path(temp)
        (root / "web").mkdir()
        handler = partial(SimpleHTTPRequestHandler, directory=str(root / "web"))
        with ThreadingHTTPServer(("127.0.0.1", 0), handler) as local:
            Thread(target=local.serve_forever, daemon=True).start()
            try:
                exercise(root, local)
            finally:
                local.shutdown()
