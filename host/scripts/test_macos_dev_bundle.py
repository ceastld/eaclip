import os
from pathlib import Path
import plistlib
import struct
import subprocess
import tempfile
import unittest

from macos_dev_bundle import build


def executable(cpu=0x0100000C, kind=2, platform=1, minimum=15 << 16):
    # Synthetic header and load commands only. Never execute the fixture.
    uuid = struct.pack("<II16s", 0x1B, 24, bytes(16))
    target = struct.pack("<6I", 0x32, 24, platform, minimum, 26 << 16, 0)
    return struct.pack("<8I", 0xFEEDFACF, cpu, 0, kind, 2, 48, 0, 0) + uuid + target


class DevBundleTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.binary = self.root / "cliphost-gpui"
        self.binary.write_bytes(executable())
        self.app = self.root / "本地测试" / "EaClip Dev.app"
        self.commands = []

    def record_tool(self, command, *, check):
        self.assertTrue(check)
        self.commands.append(command)

    def test_assembly_and_ad_hoc_tool_invocations(self):
        build(self.binary, self.app, "0.34.11", self.record_tool)
        contents = self.app / "Contents"
        plist = plistlib.loads((contents / "Info.plist").read_bytes())
        self.assertTrue(plist["NSMicrophoneUsageDescription"])
        self.assertTrue(plist["NSAudioCaptureUsageDescription"])
        self.assertEqual(plist["CFBundleName"], "EaClip Dev")
        self.assertEqual(plist["CFBundleIdentifier"], "cc.alinko.eaclip.dev")
        self.assertEqual(plist["CFBundlePackageType"], "APPL")
        self.assertEqual(plist["CFBundleShortVersionString"], "0.34.11")
        self.assertEqual(plist["LSMinimumSystemVersion"], "15.0")
        exe = contents / "MacOS" / plist["CFBundleExecutable"]
        self.assertEqual(exe.read_bytes(), executable())
        if os.name == "posix":
            self.assertTrue(os.access(exe, os.X_OK))
        lint, arch, sign, verify = self.commands
        self.assertEqual(lint[:-1], ["/usr/bin/plutil", "-lint"])
        self.assertEqual(arch[2:], ["-verify_arch", "arm64"])
        self.assertEqual(sign[:-1], ["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none"])
        self.assertEqual(verify[:-1], ["/usr/bin/codesign", "--verify", "--strict", "--verbose=2"])
        self.assertEqual(sign[-1], verify[-1])
        self.assertEqual(arch[1], sign[-1] / "Contents/MacOS/cliphost-gpui")
        self.assertEqual(lint[-1], sign[-1] / "Contents/Info.plist")
        self.assertEqual(self.binary.read_bytes(), executable())

    def test_rejects_incompatible_or_truncated_macho_before_signing(self):
        for data in [b"MZ", executable(cpu=0x01000007), executable(kind=6),
                     executable(platform=2), executable(minimum=16 << 16),
                     executable()[:-1], executable()[:32] + bytes(48)]:
            with self.subTest(data=data), self.assertRaises(ValueError):
                self.binary.write_bytes(data)
                build(self.binary, self.app, "0.34.11", self.record_tool)
            self.assertFalse(self.app.exists())
        self.assertFalse(self.commands)

    def test_rejects_invalid_version_and_unsafe_destinations(self):
        for path, version in [(self.app, "0.34.11-beta"), (self.root / "out", "1.0.0"),
                              (self.root / "Applications/Test.app", "1.0.0"),
                              (self.root / "Other.app/Test.app", "1.0.0")]:
            with self.subTest(path=path), self.assertRaises(ValueError):
                build(self.binary, path, version, self.record_tool)
            self.assertFalse(path.exists())
        self.app.mkdir(parents=True)
        marker = self.app / "preserve.txt"
        marker.write_bytes(b"original")
        with self.assertRaises(FileExistsError):
            build(self.binary, self.app, "0.34.11", self.record_tool)
        self.assertEqual(list(self.app.iterdir()), [marker])
        self.assertEqual(marker.read_bytes(), b"original")
        self.assertFalse(self.commands)

    def test_failed_signature_verification_leaves_no_bundle(self):
        def reject(command, *, check):
            if "--verify" in command:
                raise subprocess.CalledProcessError(1, command)

        with self.assertRaises(subprocess.CalledProcessError):
            build(self.binary, self.app, "0.34.11", reject)
        self.assertEqual(list(self.app.parent.iterdir()), [])
        self.assertEqual(self.binary.read_bytes(), executable())

    def test_new_destination_created_during_signing_is_not_replaced(self):
        def competing_build(command, *, check):
            if "--sign" in command:
                self.app.mkdir()

        with self.assertRaises(FileExistsError):
            build(self.binary, self.app, "0.34.11", competing_build)
        self.assertEqual(list(self.app.iterdir()), [])


if __name__ == "__main__":
    unittest.main()
