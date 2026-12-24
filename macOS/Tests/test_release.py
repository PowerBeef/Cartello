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


class ReleaseTests(unittest.TestCase):
    def test_readonly_entitlements_and_inherited_player(self):
        def grants(kind):
            path = ROOT / f"data/macos/entitlements_{kind}.plist"
            return {name.removeprefix("com.apple.security.") for name, enabled in
                    plistlib.loads(path.read_bytes()).items() if enabled}

        self.assertEqual(grants("prod"), {"app-sandbox", "network.client",
                                          "files.user-selected.read-only", "files.bookmarks.app-scope"})
        self.assertEqual(grants("child"), {"app-sandbox", "inherit"})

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
