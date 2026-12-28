"""Offline release checks. No Apple tools, credentials or real signatures."""

from contextlib import redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
import plistlib
import tempfile
import unittest

import macos_release_bundle as release
import verify_macos_release
from test_macos_dev_bundle import executable


IDENTITY = "Developer ID Application: Example Test (FAKE123456)"
PROFILE = "fake-test-profile"
JOB = "e78cadbe-87bc-4639-aeba-e7a54b5cd421"


class MacReleaseTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.output = self.root / "new output"
        self.flags = ["--output", str(self.output), "--build-number", "12", "--beta", "3"]
        self.commands = []
        self.submission = {"id": JOB, "status": "Accepted"}
        self.log = {"jobId": JOB, "status": "Accepted", "issues": None}

    def tool(self, *args):
        self.commands.append(args)
        if args[0] == "/usr/bin/otool":
            return "binary:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)"
        if args[0] == "/usr/bin/iconutil":
            args[-1].write_bytes(b"icns test fixture")
        if args[1:3] == ("notarytool", "submit"):
            return json.dumps(self.submission)
        if args[1:3] == ("notarytool", "log"):
            return json.dumps(self.log)
        return ""

    def test_default_and_explicit_dry_run_are_offline_and_leave_no_output(self):
        for flags in [[], ["--dry-run", "--format", "zip", "--notarize"]]:
            with self.subTest(flags=flags), redirect_stdout(StringIO()) as output:
                release.main(self.flags + flags, run=self.tool)
                self.assertTrue(output.getvalue().isascii())  # Windows consoles without UTF-8
                report, _ = json.JSONDecoder().raw_decode(output.getvalue())
                self.assertTrue(report["dryRun"])
                self.assertEqual(report["target"], "aarch64-apple-darwin")
                info = report["infoPlist"]
                self.assertEqual(info["CFBundleIdentifier"], "net.getquicker.cliphost.tauri")
                self.assertNotEqual(info["CFBundleIdentifier"], "cc.alinko.eaclip.dev")
                self.assertEqual(info["CFBundleVersion"], "12")
                self.assertTrue(info["NSMicrophoneUsageDescription"])
                self.assertTrue(info["NSAudioCaptureUsageDescription"])
                self.assertIn("mac-v" + info["CFBundleShortVersionString"] + "-beta.3", report["candidate"])
                self.assertEqual(report["notarizationPlanned"], "--notarize" in flags)
        self.assertFalse(self.commands)
        self.assertFalse(self.output.exists())

    def test_execution_and_keychain_authorizations_are_separate(self):
        for flags in [
            ["--execute"], ["--execute", "--identity", IDENTITY],
            ["--execute", "--build-number", "2", "--identity", "-"],
            ["--execute", "--identity", IDENTITY, "--build-number", "2", "--notarize"],
            ["--keychain-profile", PROFILE], ["--password", "fake"],
            ["--beta", "0"], ["--build-number", "-1"], ["--dry-run", "--execute"],
        ]:
            with self.subTest(flags=flags), self.assertRaises(SystemExit), redirect_stderr(StringIO()):
                release.main(flags, run=self.tool)
        self.assertFalse(self.commands)

    def test_existing_output_and_install_locations_are_rejected_before_any_tools(self):
        self.output.mkdir()
        for path in (self.output, self.root / "Applications/out", self.root / "Other.app/out"):
            with self.subTest(path=path), self.assertRaises((FileExistsError, ValueError)):
                release.main(["--output", str(path)], run=self.tool)
        self.assertFalse(self.commands)

    def test_assembly_uses_release_fusion_and_real_plist_and_icon_source(self):
        target = self.root / "target"
        binary = target / release.TARGET / "release" / release.EXE
        binary.parent.mkdir(parents=True)
        binary.write_bytes(executable())
        info = release.plan(release.options(self.flags))[-1]
        app = release.assemble(self.root, target, info, self.tool)
        self.assertEqual(plistlib.loads((app / "Contents/Info.plist").read_bytes()), info)
        self.assertEqual((app / "Contents/MacOS/cliphost-gpui").read_bytes(), executable())
        self.assertTrue((self.root / "fusion.png").read_bytes().startswith(b"\x89PNG"))
        self.assertEqual(sum(cmd[0] == "/usr/bin/sips" for cmd in self.commands), 10)
        for flag in ("--locked", "--release", "--features", "fusion", release.TARGET):
            self.assertIn(flag, self.commands[0])

    def test_disposable_release_check_has_no_distribution_identity_or_service(self):
        target = self.root / "build"
        binary = target / release.TARGET / "release" / release.EXE
        binary.parent.mkdir(parents=True)
        binary.write_bytes(executable())

        def local(*args):
            result = self.tool(*args)
            if args[1:3] == ("--fixture", "--inspect"):
                return json.dumps({"mode": "fixture", "productionHostStarted": False,
                                   "page": {"rows": [{"item": {"id": "fixture-short"}}]}})
            if args[0:2] == ("/usr/bin/hdiutil", "create"):
                args[-1].write_bytes(b"synthetic")
            return result

        self.assertEqual(verify_macos_release.verify(self.root, target, local), 9)
        info = plistlib.loads((self.root / "volume/EaClip.app/Contents/Info.plist").read_bytes())
        self.assertEqual(info["CFBundleIdentifier"], "cc.alinko.eaclip.release-check")
        signs = [cmd for cmd in self.commands if "--sign" in cmd]
        self.assertEqual(len(signs), 1)
        self.assertEqual(signs[0][signs[0].index("--sign") + 1], "-")
        self.assertIn("--timestamp=none", signs[0])
        self.assertEqual(signs[0][-3:-1], ("--entitlements", release.ENTITLEMENTS))
        self.assertFalse(any("notarytool" in c or "stapler" in c for c in self.commands))
        self.assertEqual(self.commands[-1][:2], ("/usr/bin/hdiutil", "verify"))

    def package(self, kind, notarize=True):
        flags = self.flags + ["--format", kind, "--execute", "--identity", IDENTITY]
        if notarize:
            flags += ["--notarize", "--keychain-profile", PROFILE]
        args = release.options(flags)
        _, name, _, info = release.plan(args)
        app = self.root / "volume/EaClip.app"
        with redirect_stdout(StringIO()):
            report = release.package(app, self.root / name, args, info, self.tool)
        return app, self.root / name, report

    def test_signing_alone_does_not_submit_or_staple(self):
        _, output, report = self.package("dmg", notarize=False)
        self.assertIn("unnotarized", output.name)
        self.assertIsNone(report)
        self.assertTrue(all(cmd[0] != "/usr/bin/xcrun" for cmd in self.commands))

    def test_dmg_signs_inside_out_and_only_staples_outer_container(self):
        app, archive, report = self.package("dmg")
        self.assertEqual(report, self.log)
        signatures = [cmd for cmd in self.commands if "--sign" in cmd]
        self.assertEqual([cmd[-1] for cmd in signatures], [app, archive])
        self.assertTrue(all("--timestamp" in cmd and IDENTITY in cmd for cmd in signatures))
        self.assertIn("runtime", signatures[0])
        self.assertEqual(signatures[0][-3:-1], ("--entitlements", release.ENTITLEMENTS))
        self.assertNotIn("--entitlements", signatures[1])
        self.assertIn("net.getquicker.cliphost.tauri.dmg", signatures[1])
        self.assertTrue(any("UDZO" in cmd for cmd in self.commands))
        submit, log, staple, validate = [cmd for cmd in self.commands if cmd[0] == "/usr/bin/xcrun"]
        self.assertEqual(submit[1:4], ("notarytool", "submit", archive))
        self.assertIn("--wait", submit)
        for cmd in (submit, log):
            self.assertIn("--keychain-profile", cmd)
            self.assertIn(PROFILE, cmd)
        self.assertEqual(staple[1:], ("stapler", "staple", archive))
        self.assertEqual(validate[1:], ("stapler", "validate", archive))

    def test_zip_is_recreated_from_the_stapled_app(self):
        app, archive, _ = self.package("zip")
        before, after = [cmd for cmd in self.commands if cmd[0] == "/usr/bin/ditto"]
        self.assertNotEqual(before[-1], archive)
        self.assertEqual(after[-2:], (app, archive))
        staple = self.commands.index(("/usr/bin/xcrun", "stapler", "staple", app))
        self.assertLess(self.commands.index(before), staple)
        self.assertLess(staple, self.commands.index(after))
        self.assertFalse(any("--sign" in cmd and cmd[-1] == archive for cmd in self.commands))

    def test_refused_incomplete_or_mismatched_notarization_stops_before_stapling(self):
        for result, value in [(self.submission, {"status": "Invalid"}),
                              (self.log, {"jobId": "other"}),
                              (self.log, {"issues": [{"severity": "error"}]})]:
            previous = result.copy()
            result.update(value)
            with self.subTest(result=result), self.assertRaises(ValueError):
                self.package("dmg")
            result.update(previous)
        self.assertFalse(any("stapler" in cmd for cmd in self.commands))
