"""Offline release checks. No Apple tools, credentials or real signatures."""

from contextlib import closing, redirect_stderr, redirect_stdout
from io import StringIO
import json
from pathlib import Path
import plistlib
import shutil
import sqlite3
import subprocess
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import macos_release_bundle as release
import verify_macos_release as probe
from test_macos_dev_bundle import executable


IDENTITY = "Developer ID Application: Example Test (FAKE123456)"
PROFILE = "fake-test-profile"
JOB = "e78cadbe-87bc-4639-aeba-e7a54b5cd421"


class MacReleaseTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name).resolve()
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

    def test_device_test_requires_manual_probe_and_only_retains_ciphertext(self):
        image = self.root / "check.dmg"
        image.write_bytes(b"fixture")
        probe.device_test(image, {}, self.tool)
        self.assertEqual(self.commands, [])
        env = {"EACLIP_TEST_RECIPIENT": "age1" + "q" * 58, "RUNNER_TEMP": str(self.root),
               "GITHUB_REF": "refs/heads/codex/macos-probe", "GITHUB_EVENT_NAME": "workflow_dispatch"}
        for change in [{"GITHUB_REF": "refs/heads/main"}, {"GITHUB_EVENT_NAME": "push"},
                       {"EACLIP_TEST_RECIPIENT": "-o plain.dmg"}]:
            with self.assertRaises(ValueError):
                probe.device_test(image, env | change, self.tool)
        self.assertEqual(self.commands, [])
        destination = self.root / "EaClip-test.dmg.age"
        def encrypt(*args):
            self.assertEqual(args, ("age", "-r", env["EACLIP_TEST_RECIPIENT"], "-o", destination, image))
            destination.write_bytes(b"age-encryption.org/v1\nfixture")
        with redirect_stdout(StringIO()) as output:
            probe.device_test(image, env, encrypt)
        self.assertIn("Device test DMG SHA-256", output.getvalue())
        with self.assertRaises(ValueError):
            probe.device_test(image, env, self.tool)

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

    def disposable_tool(self, *args):
        result = self.tool(*args)
        if args[:2] == (probe.HDIUTIL, "create"):
            args[-1].write_bytes(b"synthetic")
        if args[:2] == (probe.HDIUTIL, "attach"):
            self.assertIn("-readonly", args)
            self.assertIn("-nobrowse", args)
            self.mount = args[args.index("-mountpoint") + 1]
            shutil.copytree(self.root / "volume/EaClip.app", self.mount / "EaClip.app")
        if args[:2] == (probe.HDIUTIL, "detach"):
            self.assertEqual(self.mount, args[-1])
            shutil.rmtree(self.mount / "EaClip.app")
            self.mount = None
        if args[0] == probe.DITTO:
            if args[1] == "-c":
                self.assertIn("--keepParent", args)
                with zipfile.ZipFile(args[-1], "w") as archive:
                    for path in args[-2].rglob("*"):
                        if path.is_file():
                            archive.write(path, path.relative_to(args[-2].parent))
            elif args[1] == "-x":
                with zipfile.ZipFile(args[-2]) as archive:
                    archive.extractall(args[-1])
            else:
                shutil.copytree(args[-2], args[-1])
        return result

    def disposable_start(self, sandbox, binary, *args):
        self.assertIsNone(self.mount)
        self.assertTrue(binary.is_relative_to(self.root / "模拟安装 Applications"))
        self.assertTrue(sandbox.is_relative_to(self.root))
        info = plistlib.loads((binary.parents[1] / "Info.plist").read_bytes())
        self.assertEqual(info["CFBundleIdentifier"], "cc.alinko.eaclip.preview" if self.preview else
                         "cc.alinko.eaclip.release-check")
        self.assertEqual(info["CFBundleDisplayName"], "EaClip" if self.preview else "EaClip Release Check")
        if "--inspect" in args:
            return json.dumps({"mode": "fixture", "productionHostStarted": False,
                               "captureLanguage": "zh-CN", "editMenu": "编辑",
                               "page": {"rows": [{"item": {"id": "fixture-short"}}]}})
        path = args[args.index("--report") + 1]
        self.assertEqual(path.parent, sandbox)
        view = dict(isolated=True, productionHostStarted=False, nativeHostStarted=False)
        if "--fixture" in args:
            view.update(mode="fixture", language="zh-CN", query="快速复制", viewRenderCount=2,
                        rowsBuilt=1, returnedRows=1, rowBounds=[dict(width=320, height=40)])
        else:
            self.assertIn("--headless", args)
            self.assertIn("--test-instance", args)
            self.assertEqual(args[args.index("--api-port") + 1], "0")
            self.versions.append(info["CFBundleVersion"])
            root = args[args.index("--data-root") + 1]
            self.assertEqual(root.parent, sandbox)
            root.mkdir(exist_ok=True)
            with closing(sqlite3.connect(root / "userdata.db")) as db:
                db.execute("""CREATE TABLE IF NOT EXISTS clip_item (
                    id TEXT PRIMARY KEY, kind TEXT, body_text TEXT, create_time INTEGER,
                    update_time INTEGER, source_process TEXT, content_hash TEXT, extra_json TEXT)""")
                count, = db.execute("SELECT COUNT(*) FROM clip_item").fetchone()
            self.assertEqual(args[args.index("--query") + 1], probe.HISTORY_TEXT)
            view.update(mode="live", nativeHostStarted=True, returnedRows=count, query=probe.HISTORY_TEXT,
                        isolatedHistoryFirstId=probe.HISTORY_ID if count else None,
                        selectedIds=[probe.HISTORY_ID] if count else [],
                        historyReturnTop={"activeId": probe.HISTORY_ID if count else ""})
        path.write_text(json.dumps(view), encoding="utf-8")

    def run_probe(self, start=None, tool=None, *, preview=None):
        self.preview = preview
        target = self.root / "build"
        binary = target / release.TARGET / "release" / release.EXE
        binary.parent.mkdir(parents=True)
        binary.write_bytes(executable())
        self.versions = []
        with patch.object(probe, "check_volume") as check, redirect_stdout(StringIO()):
            result = probe.verify(self.root, target, tool or self.disposable_tool, start or self.disposable_start,
                                  preview=preview)
            check.assert_called_once()
            return result

    def test_preview_is_explicit_encrypted_and_rehearses_the_requested_build(self):
        env = {"EACLIP_TEST_RECIPIENT": "age1" + "q" * 58, "GITHUB_EVENT_NAME": "workflow_dispatch",
               "GITHUB_REF": "refs/heads/codex/macos-probe", "EACLIP_PREVIEW_BUILD": "7"}
        self.assertIsNone(probe.preview_build({}))
        for change in [{"GITHUB_REF": "refs/heads/main"}, {"GITHUB_EVENT_NAME": "push"},
                       {"EACLIP_TEST_RECIPIENT": ""}, {"EACLIP_PREVIEW_BUILD": "0"},
                       {"EACLIP_PREVIEW_BUILD": "10000"}, {"EACLIP_PREVIEW_BUILD": "7-beta"}]:
            with self.assertRaises(ValueError):
                probe.preview_build(env | change)
        self.assertEqual(self.run_probe(preview=probe.preview_build(env)), 9)
        self.assertEqual(self.versions, ["7", "7", "8", "7"])
        self.assertFalse(any("notarytool" in c or "stapler" in c for c in self.commands))

    def test_disposable_release_copies_offline_and_reopens_history_on_replacement_and_rollback(self):
        self.assertEqual(self.run_probe(), 9)
        self.assertEqual(self.versions, ["1", "1", "2", "1"])
        self.assertFalse(self.output.exists())
        signs = [cmd for cmd in self.commands if "--sign" in cmd]
        self.assertEqual(len(signs), 2)
        for sign in signs:
            self.assertEqual(sign[sign.index("--sign") + 1], "-")
            self.assertIn("--timestamp=none", sign)
            self.assertEqual(sign[-3:-1], ("--entitlements", release.ENTITLEMENTS))
        self.assertFalse(any("notarytool" in c or "stapler" in c for c in self.commands))
        self.assertEqual([cmd[1] for cmd in self.commands if cmd[0] == probe.HDIUTIL],
                         ["create", "verify", "attach", "detach"])
        self.assertEqual(sum(cmd[0] == probe.CODESIGN and "--verify" in cmd
                             and cmd[-1].parent.name == "模拟安装 Applications" for cmd in self.commands), 3)

    def test_only_temporary_verify_locks_retry_the_same_disk_image(self):
        image = self.root / "test.dmg"
        args = (probe.HDIUTIL, "verify", image)
        busy = subprocess.CalledProcessError(1, args, stderr="verify failed - Resource temporarily unavailable")
        broken = subprocess.CalledProcessError(1, args, stderr="verify failed - checksum mismatch")
        with patch.object(probe.time, "sleep") as sleep, redirect_stderr(StringIO()):
            with patch.object(release.subprocess, "run", side_effect=[busy, busy, subprocess.CompletedProcess(args, 0, "")]) as tool:
                probe.verify_disk_image(image, release.command)
                self.assertEqual([c.args[0] for c in tool.call_args_list], [args] * 3)
                self.assertTrue(all(c.kwargs["stderr"] == subprocess.PIPE for c in tool.call_args_list))
                self.assertEqual([c.args[0] for c in sleep.call_args_list], [1, 3])
            for failure, attempts in ((busy, 3), (broken, 1)):
                with patch.object(release, "command", side_effect=failure) as tool:
                    with self.assertRaises(subprocess.CalledProcessError):
                        probe.verify_disk_image(image, tool)
                    self.assertEqual(tool.call_count, attempts)

    def test_invalid_volume_or_app_never_launches_and_always_detaches(self):
        def corrupt(*args):
            result = self.disposable_tool(*args)
            if args[:2] == (probe.HDIUTIL, "attach"):
                (self.mount / "EaClip.app/Contents/Resources/EaClip.icns").write_bytes(b"wrong")
            return result

        with self.assertRaisesRegex(ValueError, "differs from the signed source"):
            self.run_probe(start=lambda *_: self.fail("unexpected launch"), tool=corrupt)
        self.assertIsNone(self.mount)
        self.assertEqual(self.commands[-1][1], "detach")

    def test_failed_install_detaches_without_running_the_app(self):
        def fail_copy(*args):
            if args[0] == probe.DITTO:
                raise OSError("copy failed")
            return self.disposable_tool(*args)

        with self.assertRaisesRegex(OSError, "copy failed"):
            self.run_probe(tool=fail_copy)
        self.assertIsNone(self.mount)
        self.assertEqual(self.commands[-1][1], "detach")

    def test_install_rejects_wrong_shortcut_or_writable_mount(self):
        mount = self.root
        with patch.object(Path, "is_mount", return_value=True), \
                patch.object(probe.os, "statvfs", create=True) as stat, \
                patch.object(probe.os, "ST_RDONLY", 1, create=True), \
                patch.object(probe.os, "readlink", return_value="/Applications") as link:
            stat.return_value.f_flag = 0
            with self.assertRaisesRegex(ValueError, "read-only"):
                probe.check_volume(mount)
            stat.return_value.f_flag = 1
            probe.check_volume(mount)
            link.return_value = "/tmp"
            with self.assertRaisesRegex(ValueError, "shortcut"):
                probe.check_volume(mount)

    def test_launch_must_render_and_remain_isolated(self):
        def blank(sandbox, binary, *args):
            result = self.disposable_start(sandbox, binary, *args)
            if "--report" in args:
                path = args[args.index("--report") + 1]
                report = json.loads(path.read_bytes())
                report["rowBounds"] = []
                path.write_text(json.dumps(report), encoding="utf-8")
            return result

        with self.assertRaisesRegex(ValueError, "GPUI"):
            self.run_probe(start=blank)
        self.assertFalse(self.versions)

    def test_replacement_must_show_the_expected_id_even_when_database_is_correct(self):
        def select_another(sandbox, binary, *args):
            result = self.disposable_start(sandbox, binary, *args)
            if len(self.versions) == 3:
                path = args[args.index("--report") + 1]
                view = json.loads(path.read_bytes())
                view.update(selectedIds=["different"], historyReturnTop={"activeId": "different"})
                path.write_text(json.dumps(view), encoding="utf-8")
            return result

        with self.assertRaisesRegex(ValueError, "selection during replacement"):
            self.run_probe(start=select_another)

    def test_hidden_window_requires_the_saved_result_even_after_resetting_selection(self):
        def hide(sandbox, binary, *args):
            result = self.disposable_start(sandbox, binary, *args)
            if len(self.versions) > 1:
                path = args[args.index("--report") + 1]
                view = json.loads(path.read_bytes())
                view.update(selectedIds=[], historyReturnTop={"activeId": ""}, keyboard={"visible": False})
                if len(self.versions) == 4:
                    view["isolatedHistoryFirstId"] = "another"
                path.write_text(json.dumps(view), encoding="utf-8")
            return result

        with self.assertRaisesRegex(ValueError, "search result during rollback"):
            self.run_probe(start=hide)

    def test_rollback_checks_record_contents_even_if_the_window_lists_one_row(self):
        def replace_text(sandbox, binary, *args):
            result = self.disposable_start(sandbox, binary, *args)
            if len(self.versions) == 4:
                root = args[args.index("--data-root") + 1]
                with closing(sqlite3.connect(root / "userdata.db")) as db, db:
                    db.execute("UPDATE clip_item SET body_text='changed'")
            return result

        with self.assertRaisesRegex(ValueError, "survive rollback"):
            self.run_probe(start=replace_text)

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
