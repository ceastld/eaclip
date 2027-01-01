#!/usr/bin/env python3
"""Prepare an Apple Silicon EaClip release candidate locally (Python 3.11+).

Default mode validates repository inputs offline. --execute uses an existing
Developer ID Application identity and Apple's timestamp service. --notarize
additionally submits the candidate to Apple via a saved Keychain profile.
Confirm the GPUI product identifier with the developer account before signing.
This script never installs, tags or publishes a release.
"""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib
import uuid

from macos_dev_bundle import check_macho
from release_request import version as workspace_version


HOST = Path(__file__).resolve().parents[1]
TARGET = "aarch64-apple-darwin"
MINIMUM = "15.0"
EXE = "cliphost-gpui"
ENTITLEMENTS = Path(__file__).with_name("macos_audio.entitlements").resolve()


def product():
    if plistlib.loads(ENTITLEMENTS.read_bytes()) != {"com.apple.security.device.audio-input": True}:
        raise ValueError("Expected only the Hardened Runtime microphone entitlement")
    crate = HOST / "crates" / EXE
    manifest = tomllib.loads((crate / "Cargo.toml").read_text("utf-8"))
    features = manifest["features"]
    gpui = manifest["target"]['cfg(target_os = "macos")']["dependencies"]["gpui"]
    if ("fusion" not in features["default"] or "rustshot/embedded-host" not in features["fusion"]
            or "font-kit" not in gpui["features"] or manifest["package"]["version"] != {"workspace": True}):
        raise ValueError("Expected full GPUI + RustShot, native fonts and the workspace version")
    version = ".".join(map(str, workspace_version((HOST / "Cargo.toml").read_text("utf-8"))))
    lock = tomllib.loads((HOST / "Cargo.lock").read_text("utf-8"))
    if not any(p["name"] == EXE and p["version"] == version for p in lock["package"]):
        raise ValueError("GPUI version does not match Cargo.lock")
    source = (crate / "src/instance.rs").read_text("utf-8")
    match = re.search(r'^pub const PRODUCT_IDENTIFIER: &str = "([A-Za-z0-9.-]+)";', source, re.M)
    if not match or match[1].endswith(".dev"):
        raise ValueError("Missing production GPUI identifier")
    return version, match[1]


def icon_png():
    """Use the embedded 256px PNG from the same Fusion icon as Windows."""
    data = (HOST / "resources/fusion.ico").read_bytes()
    zero, kind, count = struct.unpack_from("<HHH", data)
    if (zero, kind) == (0, 1):
        for n in range(count):
            w, h, size, start = struct.unpack_from("<BB6xII", data, 6 + 16 * n)
            frame = data[start:start + size]
            if (not w and not h and len(frame) == size and frame.startswith(b"\x89PNG\r\n\x1a\n")
                    and struct.unpack_from(">II", frame, 16) == (256, 256)):
                return frame
    raise ValueError("Missing 256px PNG in fusion.ico")


def options(argv):
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--dry-run", action="store_true", help="Offline checks only (default)")
    mode.add_argument("--execute", action="store_true", help="Build and sign on Apple Silicon")
    parser.add_argument("--format", choices=("dmg", "zip"), default="dmg")
    parser.add_argument("--output", type=Path, help="New directory for the candidate and audit files")
    parser.add_argument("--build-number", type=int, help="Increment CFBundleVersion on every release")
    parser.add_argument("--beta", type=int, help="Preview number for mac-vX.Y.Z-beta.N")
    parser.add_argument("--identity", help="Full Developer ID Application certificate name in Keychain")
    parser.add_argument("--notarize", action="store_true", help="Submit to Apple only with --execute")
    parser.add_argument("--keychain-profile", help="Existing notarytool Keychain profile name")
    args = parser.parse_args(argv)
    if any(n is not None and n <= 0 for n in (args.beta, args.build_number)):
        parser.error("Build and beta numbers must be positive")
    if args.execute and (not args.build_number or not args.identity):
        parser.error("--execute requires --build-number and --identity")
    if args.identity is not None and not re.fullmatch(
            r"Developer ID Application: [^\r\n]+ \([A-Z0-9]{10}\)", args.identity):
        parser.error("Use a Developer ID Application identity including its Team ID")
    if args.keychain_profile is not None and (
            not args.notarize or not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_. -]*", args.keychain_profile)):
        parser.error("Specify an existing Keychain profile name with --notarize")
    if args.execute and args.notarize and not args.keychain_profile:
        parser.error("--notarize requires --keychain-profile for execution")
    return args


def plan(args):
    version, identifier = product()
    icon_png()
    tag = f"mac-v{version}" + (f"-beta.{args.beta}" if args.beta else "")
    number = args.build_number or 1  # Example only. Execution requires an explicit number.
    stem = f"EaClip-{tag}-build{number}-arm64" + ("" if args.notarize else "-unnotarized")
    output = args.output or HOST / "target/macos-dist" / f"{stem}-{args.format}"
    output = output.parent.resolve() / output.name
    if os.path.lexists(output):
        raise FileExistsError(f"Refusing to overwrite {output}")
    if any(s.lower() == "applications" or s.lower().endswith(".app") for s in output.parts):
        raise ValueError("Select an output directory outside Applications and app bundles")
    info = {
        "CFBundleName": "EaClip", "CFBundleDisplayName": "EaClip",
        "CFBundleIdentifier": identifier, "CFBundleExecutable": EXE,
        "CFBundlePackageType": "APPL", "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleIconFile": "EaClip.icns", "CFBundleShortVersionString": version,
        "CFBundleVersion": str(number), "LSMinimumSystemVersion": MINIMUM,
        "NSHighResolutionCapable": True,
        "NSAudioCaptureUsageDescription": "开启录制系统声音后，EaClip 会将电脑播放的声音保存到录屏文件中。",
        "NSMicrophoneUsageDescription": "仅在录屏时勾选麦克风后，EaClip 才将麦克风声音写入录制文件。",
    }
    return output, f"{stem}.{args.format}", tag, info


def command(*args):
    env = dict(os.environ, MACOSX_DEPLOYMENT_TARGET=MINIMUM)
    # The install probe can distinguish a transient disk-image lock from
    # a failed checksum. Leave the live output of every other tool alone.
    errors = subprocess.PIPE if args[:2] == ("/usr/bin/hdiutil", "verify") else None
    return subprocess.run(args, cwd=HOST, env=env, check=True, text=True,
                          stdout=subprocess.PIPE, stderr=errors).stdout.strip()


def assemble(stage, target, info, run):
    run("cargo", "build", "--release", "--locked", "--target", TARGET, "--target-dir", target,
        "-p", EXE, "--bin", EXE, "--features", "fusion")
    app = stage / "volume/EaClip.app"
    contents = app / "Contents"
    binary = contents / "MacOS" / EXE
    binary.parent.mkdir(parents=True)
    shutil.copyfile(target / TARGET / "release" / EXE, binary)
    check_macho(binary)
    binary.chmod(0o755)
    run("/usr/bin/lipo", binary, "-verify_arch", "arm64")
    libraries = run("/usr/bin/otool", "-L", binary).splitlines()[1:]
    if not libraries or any(not lib.strip().startswith(("/usr/lib/", "/System/Library/")) for lib in libraries):
        raise ValueError("Unexpected non-system dependency. Review otool -L before signing")
    plist = contents / "Info.plist"
    plist.write_bytes(plistlib.dumps(info))
    run("/usr/bin/plutil", "-lint", plist)
    iconset = stage / "EaClip.iconset"
    iconset.mkdir()
    source = stage / "fusion.png"
    source.write_bytes(icon_png())
    for points in (16, 32, 128, 256, 512):
        for scale, suffix in [(1, ""), (2, "@2x")]:
            pixels = str(points * scale)
            path = iconset / f"icon_{points}x{points}{suffix}.png"
            run("/usr/bin/sips", "-z", pixels, pixels, source, "--out", path)
    resources = contents / "Resources"
    resources.mkdir()
    icon = resources / info["CFBundleIconFile"]
    run("/usr/bin/iconutil", "-c", "icns", iconset, "-o", icon)
    if not icon.read_bytes().startswith(b"icns"):
        raise ValueError("Invalid generated application icon")
    return app


def notarize(archive, target, profile, run):
    auth = ["--keychain-profile", profile]
    submission = json.loads(run("/usr/bin/xcrun", "notarytool", "submit", archive, *auth,
                                "--wait", "--output-format", "json"))
    job = str(uuid.UUID(submission["id"]))
    print(f"Apple notarization submission {job}", flush=True)
    report = json.loads(run("/usr/bin/xcrun", "notarytool", "log", job, *auth))
    if (submission.get("status") != "Accepted" or report.get("status") != "Accepted"
            or str(report.get("jobId")).lower() != job
            or any(i.get("severity") == "error" for i in report.get("issues") or [])):
        raise ValueError(f"Notarization failed. Review the Apple log for {job}")
    run("/usr/bin/xcrun", "stapler", "staple", target)
    run("/usr/bin/xcrun", "stapler", "validate", target)
    return report


def disk_image(app, archive, run):
    run("/bin/ln", "-s", "/Applications", app.parent / "Applications")
    run("/usr/bin/hdiutil", "create", "-srcfolder", app.parent, "-volname", "EaClip",
        "-format", "UDZO", "-o", archive)


def zip_app(app, archive, run):
    run("/usr/bin/ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", app, archive)


def package(app, archive, args, info, run):
    sign = ["/usr/bin/codesign", "--force", "--sign", args.identity, "--timestamp"]
    verify = ["/usr/bin/codesign", "--verify", "--strict", "--verbose=2"]
    run(*sign, "--options", "runtime", "--entitlements", ENTITLEMENTS, app)
    run(*verify, "--deep", app)
    if args.format == "dmg":
        disk_image(app, archive, run)
        run(*sign, "--identifier", info["CFBundleIdentifier"] + ".dmg", archive)
        run(*verify, archive)
        if args.notarize:
            log = notarize(archive, archive, args.keychain_profile, run)
            run(*verify, archive)
            run("/usr/sbin/spctl", "--assess", "--type", "open", "--context", "context:primary-signature", archive)
            return log
    else:
        if args.notarize:
            # ZIP files cannot be stapled. Submit once, then archive the stapled app.
            submission = app.parent.parent / "submission.zip"
            zip_app(app, submission, run)
            log = notarize(submission, app, args.keychain_profile, run)
            run(*verify, "--deep", app)
            run("/usr/sbin/spctl", "--assess", "--type", "execute", app)
        zip_app(app, archive, run)
        if args.notarize:
            return log
    return None


def main(argv=None, run=command):
    args = options(argv)
    output, filename, tag, info = plan(args)
    if not args.execute:
        print(json.dumps({"dryRun": True, "target": TARGET, "features": ["fusion"],
                          "infoPlist": info, "candidate": str(output / filename),
                          "notarizationPlanned": args.notarize}, indent=2))
        print("Offline checks passed. Confirm the bundle ID with your Apple developer account.")
        return
    if sys.platform != "darwin" or platform.machine() != "arm64":
        raise ValueError("Execute on a native Apple Silicon Mac")
    commit = run("git", "rev-parse", "HEAD")
    dirty = bool(run("git", "status", "--porcelain"))
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output.parent) as folder:
        stage = Path(folder)
        app = assemble(stage, HOST / "target/macos-dist-build", info, run)
        archive = stage / filename
        log = package(app, archive, args, info, run)
        with archive.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        audit = {"commit": commit, "dirty": dirty, "tag": tag, "file": filename, "sha256": digest,
                 "infoPlist": info, "notarizationId": log["jobId"] if log else None}
        output.mkdir()
        (output / "build.json").write_text(json.dumps(audit, indent=2) + "\n", encoding="utf-8")
        (output / f"{filename}.sha256").write_text(f"{digest}  {filename}\n", encoding="utf-8")
        if log:
            (output / "notary-log.json").write_text(json.dumps(log, indent=2) + "\n", encoding="utf-8")
        archive.rename(output / filename)
        if log:
            print("Review the notarization log and test installation on a clean Mac before distribution.")
        else:
            print("Signed only. This candidate has not been notarized. Do not distribute.")
    print(output / filename)


if __name__ == "__main__":
    try:
        main()
    except (OSError, KeyError, ValueError, struct.error, subprocess.CalledProcessError) as error:
        sys.exit(str(error))
