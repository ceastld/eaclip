#!/usr/bin/env python3
"""Assemble an ad hoc signed EaClip Dev.app for local macOS testing only. No distribution."""

import argparse
import os
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile


def check_macho(binary):
    """Require a thin arm64 executable targeting macOS 15.0 or earlier."""
    with binary.open("rb") as source:
        header = source.read(32)
        if len(header) != 32:
            raise ValueError("Truncated Mach-O header")
        magic, cpu, _, kind, count, size, _, _ = struct.unpack("<8I", header)
        if (magic, cpu, kind) != (0xFEEDFACF, 0x0100000C, 2):
            raise ValueError("Expected an arm64 Mach-O executable")
        end = 32 + size
        if end > binary.stat().st_size or count > size // 8:
            raise ValueError("Invalid Mach-O load command table")
        macos = False
        for _ in range(count):
            start = source.tell()
            if start + 8 > end:
                raise ValueError("Missing Mach-O load command")
            command, length = struct.unpack("<II", source.read(8))
            if length < 8 or length % 8 or start + length > end:
                raise ValueError("Invalid Mach-O load command size")
            if command == 0x32:  # LC_BUILD_VERSION
                if length < 24 or macos:
                    raise ValueError("Invalid LC_BUILD_VERSION")
                platform, minimum, _, tools = struct.unpack("<4I", source.read(16))
                if platform != 1 or not 0 < minimum <= (15 << 16) or length != 24 + tools * 8:
                    raise ValueError("Rebuild for macOS with MACOSX_DEPLOYMENT_TARGET=15.0")
                macos = True
            source.seek(start + length)
        if not macos or source.tell() != end:
            raise ValueError("Missing or invalid macOS build version")


def build(binary, output, version, run=subprocess.run):
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Expected a three-part numeric version")
    if output.suffix != ".app" or not binary.is_file():
        raise ValueError("Specify an existing binary and a new .app path")
    if os.path.lexists(output):
        raise FileExistsError(f"Refusing to overwrite {output}")
    parent = output.parent.resolve()
    if any(p.lower() == "applications" or p.lower().endswith(".app") for p in parent.parts):
        raise ValueError("Choose a build directory outside Applications and existing bundles")
    output = parent / output.name
    parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=parent) as stage:
        app = Path(stage) / output.name
        contents = app / "Contents"
        exe = contents / "MacOS" / "cliphost-gpui"
        exe.parent.mkdir(parents=True)
        shutil.copyfile(binary, exe)
        check_macho(exe)
        exe.chmod(0o755)
        plist = contents / "Info.plist"
        plist.write_bytes(plistlib.dumps({
            "CFBundleName": "EaClip Dev", "CFBundleIdentifier": "cc.alinko.eaclip.dev",
            "CFBundleDisplayName": "EaClip Dev", "CFBundleInfoDictionaryVersion": "6.0",
            "CFBundlePackageType": "APPL", "CFBundleExecutable": exe.name,
            "CFBundleShortVersionString": version, "CFBundleVersion": "1",
            "LSMinimumSystemVersion": "15.0", "NSHighResolutionCapable": True,
            "NSAudioCaptureUsageDescription": "仅在录屏时勾选系统音频后，EaClip 才将系统声音写入录制文件。",
            "NSMicrophoneUsageDescription": "仅在录屏时勾选麦克风后，EaClip 才将麦克风声音写入录制文件。",
        }))
        run(["/usr/bin/plutil", "-lint", plist], check=True)
        run(["/usr/bin/lipo", exe, "-verify_arch", "arm64"], check=True)
        run(["/usr/bin/codesign", "--force", "--sign", "-", "--timestamp=none", app], check=True)
        run(["/usr/bin/codesign", "--verify", "--strict", "--verbose=2", app], check=True)
        output.mkdir()  # Reserve exclusively, even if another build just finished.
        contents.rename(output / "Contents")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--version", required=True)
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Run on macOS with Apple developer tools")
    try:
        build(args.binary, args.output, args.version)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.error(str(error))
    print(f"Verified {args.output} for local development only. Do not distribute.")
