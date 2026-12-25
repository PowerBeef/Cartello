"""Portable release policy and offline qualification checks. No Apple credentials involved."""
import json
from pathlib import Path
import plistlib
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "macOS/Dependencies"))
import release
from package import cheat_catalog


class ReleaseTests(unittest.TestCase):
    def test_readonly_entitlements_and_inherited_player(self):
        def grants(kind):
            path = ROOT / f"data/macos/entitlements_{kind}.plist"
            return {name.removeprefix("com.apple.security.") for name, enabled in
                    plistlib.loads(path.read_bytes()).items() if enabled}

        prod = plistlib.loads((ROOT / "data/macos/entitlements_prod.plist").read_bytes())
        self.assertEqual(prod["com.apple.security.temporary-exception.mach-lookup.global-name"],
                         ["io.github.powerbeef.cartello-spks", "io.github.powerbeef.cartello-spki"])
        self.assertEqual(grants("prod"), {"app-sandbox", "network.client",
                                          "temporary-exception.mach-lookup.global-name",
                                          "files.user-selected.read-only", "files.bookmarks.app-scope"})
        self.assertEqual(grants("child"), {"app-sandbox", "inherit"})

    def test_offline_cheat_inventory(self):
        games = cheat_catalog()
        self.assertGreaterEqual(len(games), 679)
        count = 0
        for filename, data in games.items():
            self.assertRegex(filename, r"^[0-9A-F]{8}-[0-9A-F]{8}-C[0-9A-F]{2}\.json$")
            entries = json.loads(data)
            self.assertTrue(entries)
            count += len(entries)
        self.assertGreaterEqual(count, 10909)
        self.assertNotIn("Infinite Turbo\\Player 2", json.loads(games["36FA35EB-E85E2E36-C45.json"]))

    def test_public_dependencies_and_version(self):
        manifest = tomllib.loads((ROOT / "Cargo.toml").read_text())
        self.assertEqual(manifest["features"]["default"], [])
        for name, features in (("postcard", {"use-std"}), ("fatfs", {"std", "alloc"})):
            dep = manifest["dependencies"][name]
            self.assertFalse(dep["default-features"])
            self.assertEqual(set(dep["features"]), features)
        info = plistlib.loads((ROOT / "macOS/Info.plist").read_bytes())
        self.assertEqual(info["CFBundleShortVersionString"], release.version())

    def test_release_refusals_precede_signing(self):
        version = "v" + release.version()
        with patch.object(release, "command") as execute:
            for tag, build in ((version + ".0", "1"), ("vnext", "2"), (version, "0"),
                               (version, "-2"), (version, "1.0")):
                with self.assertRaises(SystemExit):
                    release.distribute(tag, build)
            with patch.object(release, "output", return_value="modified"):
                with self.assertRaisesRegex(SystemExit, "clean recursive"):
                    release.distribute(version, "1")
            execute.assert_not_called()

    def test_signed_entitlements_use_xml_and_reject_unexpected_grants(self):
        app = Path("Cartello.app")
        for kind in ("child", "prod"):
            grants = (ROOT / f"data/macos/entitlements_{kind}.plist").read_bytes()
            with patch.object(release.subprocess, "check_output", return_value=grants) as display:
                release.verify_entitlements(app, kind)
                display.assert_called_once_with(["codesign", "-d", "--entitlements", "-", "--xml", app])
                extra = plistlib.loads(grants)
                extra["com.apple.security.get-task-allow"] = True
                display.return_value = plistlib.dumps(extra)
                with self.assertRaisesRegex(SystemExit, "Unexpected signed entitlements"):
                    release.verify_entitlements(app, kind)

    def test_notarization_checks_apple_status_and_submitted_bytes(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(release, "command") as run:
            folder = Path(temp)
            archive = folder / "submission.zip"
            archive.write_bytes(b"qualified")
            log = folder / "notary-log.json"
            for asc in (True, False):
                keychain, cli = (None, "test") if asc else ("test", None)
                for status, digest, accepted in (("Accepted", release.fingerprint(archive), True),
                                                 ("Accepted", "wrong", False),
                                                 ("Invalid", release.fingerprint(archive), False)):
                    receipt = ({"data": {"id": "abc", "attributes": {"status": status}}}
                               if asc else {"id": "abc", "status": status})
                    log.write_text(json.dumps({"status": "Accepted", "sha256": digest}))
                    with patch.object(release, "ZIP", archive), patch.object(
                            release, "output", return_value=json.dumps(receipt)) as submit:
                        if accepted:
                            release.notarize(folder, keychain, cli)
                        else:
                            with self.assertRaises(SystemExit):
                                release.notarize(folder, keychain, cli)
                        self.assertEqual(submit.call_args.args[0], "asc" if asc else "xcrun")
                        self.assertIn(archive, submit.call_args.args)
                        self.assertIn("abc", run.call_args.args)
                        self.assertEqual(run.call_args.args[-1], log)

    def test_qualification_is_bound_to_source_and_app(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "test.zip"
            source.write_bytes(b"source")
            evidence = root / "test.json"
            for sha, binary in (("wrong", "now"), (release.fingerprint(source), "before")):
                evidence.write_text(json.dumps(dict(source=sha, signature=binary)))
                with (
                    patch.object(release, "check_tag"),
                    patch.object(release, "verify_build", return_value={"signature": "now"}),
                    patch.object(release, "SOURCE", source),
                    patch.object(release, "EVIDENCE", evidence),
                    patch.object(release, "command") as execute,
                ):
                    with self.assertRaisesRegex(SystemExit, "Qualify this exact"):
                        release.distribute("v1.2.3", "1")
                    execute.assert_not_called()

    def test_update_feed_only_offers_versioned_public_mac_archive(self):
        import base64
        from xml.etree import ElementTree as xml
        import sparkle

        signature = base64.b64encode(b"s" * 64).decode()
        notes = 'Controls <test> & improvements'
        root = xml.fromstring(sparkle.feed_xml("1.10.0", "143", 6512, signature, notes))
        ns = {"s": sparkle.NS}
        self.assertEqual(root.findtext("channel/s:bundleIdentifier", namespaces=ns),
                         "io.github.powerbeef.cartello")
        item = root.find("channel/item")
        self.assertEqual(item.findtext("s:shortVersionString", namespaces=ns), "1.10.0")
        self.assertEqual(item.findtext("s:version", namespaces=ns), "143")
        self.assertEqual(item.findtext("description"), notes)
        enclosure = item.find("enclosure")
        self.assertEqual(enclosure.get("url"),
                         "https://github.com/PowerBeef/Cartello/releases/download/v1.10.0/Cartello-macOS-arm64.zip")
        self.assertEqual(enclosure.get("length"), "6512")
        self.assertEqual(enclosure.get(f"{{{sparkle.NS}}}edSignature"), signature)
        for version, build in [("1.3.0-beta", "1"), ("1.2.3", "0"), ("1.0", "30")]:
            with self.assertRaises(SystemExit):
                sparkle.feed_xml(version, build, 100, signature, notes)

    def test_update_policy_and_signer(self):
        import base64
        import sparkle

        for field in ("SUVerifyUpdateBeforeExtraction", "SURequireSignedFeed",
                      "SURequireFeedBundleIdentifier", "SUEnableInstallerLauncherService"):
            self.assertIs(sparkle.SETTINGS[field], True)
        for field in ("SUAllowsPackageUpdates", "SUAutomaticallyUpdate", "SUAllowsAutomaticUpdates"):
            self.assertIs(sparkle.SETTINGS[field], False)
        with patch.object(sparkle.subprocess, "check_output", return_value="mismatched"):
            for key in [None, "invalid", base64.b64encode(b"x" * 32).decode()]:
                with self.assertRaises(SystemExit):
                    sparkle.check_signer(ROOT, {"SUPublicEDKey": key})
