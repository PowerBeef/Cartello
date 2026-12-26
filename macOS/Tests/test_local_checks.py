"""Local release checks use disposable files and never authenticate or publish."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "Dependencies"))
import local_checks as checks
import release


class LocalChecksTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)

    def test_local_toolchain_review_never_changes_the_pin(self):
        pin = self.folder / "rust-toolchain.toml"
        pin.write_text('[toolchain]\nchannel = "1.2.3"\n')
        before = pin.read_bytes()
        with (patch.object(checks, "ROOT", self.folder), patch.object(checks, "read") as read,
              patch("builtins.print") as log):
            for version, expected in [("1.2.3", 1), ("1.10.0", 2)]:
                read.return_value = f'[pkg.rust]\nversion = "{version} (mock)"\n'
                log.reset_mock()
                checks.toolchain()
                self.assertEqual(log.call_count, expected)
                self.assertEqual(pin.read_bytes(), before)

    def test_private_defaults_and_explicit_profile_override(self):
        config = self.folder / "config.json"
        config.write_text(json.dumps({"SIGN_IDENTITY": "stored", "CARTELLO_ASC_PROFILE": "test"}))
        with patch.object(release, "CONFIG", config), patch.dict(
                os.environ, {"SIGN_IDENTITY": "selected", "CARTELLO_NOTARY_PROFILE": "local"}, clear=True):
            config.chmod(0o644)
            with self.assertRaisesRegex(SystemExit, "owner-only"):
                release.load_settings()
            config.chmod(0o600)
            release.load_settings()
            self.assertEqual(release.signing_settings(), ("selected", "local", None))
            config.write_text('{"PATH":"/untrusted"}')
            with self.assertRaisesRegex(SystemExit, "Invalid release configuration"):
                release.load_settings()

    def test_both_locks_use_one_fresh_database_and_either_can_fail(self):
        def report(found):
            return subprocess.CompletedProcess([], int(found), stdout=json.dumps({
                "settings": {"ignore": []}, "database": {"advisory-count": 42},
                "lockfile": {"dependency-count": 1}, "warnings": {},
                "vulnerabilities": {"count": int(found), "found": found, "list": []},
            }))

        for flags in [(True, False), (False, True), (False, False)]:
            with (patch.object(checks, "audit_tool", return_value="cargo-audit"),
                  patch.object(checks, "run") as clone, patch.object(checks, "read", return_value="test"),
                  patch.object(checks.subprocess, "run", side_effect=[report(v) for v in flags]) as scan,
                  patch("builtins.print")):
                if any(flags):
                    with self.assertRaisesRegex(SystemExit, "RustSec check failed"):
                        checks.rustsec()
                else:
                    self.assertEqual(set(checks.rustsec()["files"]), set(checks.LOCKS))
                clone.assert_called_once()
                self.assertIn(checks.RUSTSEC, clone.call_args.args)
                self.assertEqual(scan.call_count, 2)
                for call, lock in zip(scan.call_args_list, checks.LOCKS):
                    args = call.args[0]
                    self.assertEqual(args[args.index("--db") + 1], clone.call_args.args[-1])
                    self.assertIn(checks.ROOT / lock, args)
                    self.assertNotIn("--ignore", args)
                    self.assertNotIn("--no-yanked", args)

    def test_release_metadata_replaces_executable(self):
        with patch.object(release, "release_floor", return_value=dict(version="1.0.0", build=3)):
            with patch.object(release, "version", return_value="1.0.0"):
                with self.assertRaisesRegex(SystemExit, "release version"):
                    release.check_sequence("4")
            with patch.object(release, "version", return_value="1.1.0"):
                with self.assertRaisesRegex(SystemExit, "build number"):
                    release.check_sequence("3")
                release.check_sequence("4")
        with patch.dict(os.environ, {"CARTELLO_SPARKLE_PUBLIC_KEY": "A"*43 + "="}):
            with self.assertRaisesRegex(SystemExit, "approved public key"):
                release.release_floor()

    def test_failed_refresh_stops_before_signing(self):
        evidence = self.folder / "qualified.json"
        source = self.folder / "source.zip"
        source.write_bytes(b"source")
        evidence.write_text(json.dumps({"source": release.fingerprint(source), "rustsec": {"files": {}}}))
        with (patch.object(release, "check_tag"), patch.object(release, "check_sequence"),
              patch.object(release, "SOURCE", source),
              patch.object(release, "EVIDENCE", evidence), patch.object(release, "verify_build", return_value={}),
              patch.object(release, "signing_settings", return_value=("identity", None, "asc")),
              patch.object(checks, "HOME", self.folder), patch.object(release, "command") as sign,
              patch.object(checks, "run", side_effect=subprocess.CalledProcessError(1, "git")),
              patch.object(checks, "audit_tool", return_value="audit"), patch.object(checks, "read"),
              patch.object(release.sparkle, "check_signer") as key):
            with self.assertRaises(subprocess.CalledProcessError):
                release.distribute("v2.0.0", "6")
            sign.assert_not_called()
            key.assert_not_called()

    def test_all_checks_never_load_credentials_or_publish(self):
        with (patch.object(sys, "argv", ["release.py", "all"]),
              patch.object(release, "load_settings") as settings, patch.object(release, "draft") as draft,
              patch.object(checks, "portable") as portable, patch.object(checks, "build") as build,
              patch.object(checks, "rustsec", return_value={}) as audit, patch.object(checks, "mac_environment"),
              patch.object(release, "local_native") as native, patch("builtins.print")):
            release.main()
            for action in [portable, build, audit]:
                action.assert_called_once()
            native.assert_called_once_with(True)
            settings.assert_not_called()
            draft.assert_not_called()

    def test_only_three_release_assets_and_their_checksums(self):
        for name in ("Cartello-macOS-arm64.zip", "Cartello-source.zip", "appcast.xml"):
            file = self.folder / name
            file.write_bytes(b"verified")
            (self.folder / (name + ".sha256")).write_text(release.fingerprint(file) + "  " + name + "\n")
        self.assertEqual(len(release.verify_assets(self.folder)), 6)
        extra = self.folder / "private.json"
        extra.write_text("private")
        with self.assertRaisesRegex(SystemExit, "six public files"):
            release.verify_assets(self.folder)
        extra.unlink()
        file.write_bytes(b"changed")
        with self.assertRaisesRegex(SystemExit, "Invalid checksum"):
            release.verify_assets(self.folder)

    def test_long_runs_use_separate_outputs_and_no_game_folder(self):
        with patch.object(checks, "results", return_value=self.folder), patch.object(checks, "test") as test:
            checks.endurance()
            calls = [call.args for call in test.call_args_list if call.args[0] == "graphics"]
            self.assertEqual([args[args.index("--fields") + 1] for args in calls], ["7200", "7200", "108000"])
            self.assertEqual(len({args[-1] for args in calls}), 3)
            self.assertTrue(all("--timing" in args and "--roms" not in args for args in calls))
            self.assertIn("--fresh-cache", calls[1])

    def test_draft_requires_matching_remote_commit_and_checks_downloaded_bytes(self):
        tag, build = "v1.2.3", "6"
        record = self.folder / tag / build
        folder = record / "Distribution"
        folder.mkdir(parents=True)
        for name in release.PACKAGES:
            file = folder / name
            file.write_bytes(name.encode())
            (folder / (name + ".sha256")).write_text(release.fingerprint(file) + "  " + name + "\n")
        digests = release.verify_assets(folder)
        (record / "verified.json").write_text(json.dumps(digests))
        (record / "qualification.json").write_text(json.dumps(
            {"commit": "abc", "source": digests[release.SOURCE.name], "build": build}))
        (record / "notary-log.json").write_text('{"status":"Accepted"}')

        def simulate(*args):
            if args[2] == "create":
                self.assertIn("--draft", args)
                self.assertIn("--verify-tag", args)
                self.assertEqual(set(args[-6:]), set(folder.iterdir()))
            else:
                self.assertEqual(args[2], "download")
                for file in folder.iterdir():
                    (Path(args[-1]) / file.name).write_bytes(file.read_bytes())
                if altered:
                    (Path(args[-1]) / release.ZIP.name).write_bytes(b"wrong")

        with (patch.object(release, "check_tag"), patch.object(checks, "HOME", self.folder),
              patch.object(release, "output") as git, patch("builtins.print"),
              patch.object(release, "command", side_effect=simulate) as call):
            git.side_effect = ["abc", "old\trefs/tags/" + tag]
            with self.assertRaisesRegex(SystemExit, "reviewed tag"):
                release.draft(tag, build)
            call.assert_not_called()
            for altered in (False, True):
                git.side_effect = ["abc", f"tag\trefs/tags/{tag}\nabc\trefs/tags/{tag}^{{}}"]
                if altered:
                    with self.assertRaisesRegex(SystemExit, "checksum"):
                        release.draft(tag, build)
                else:
                    release.draft(tag, build)
            self.assertEqual(call.call_count, 4)
