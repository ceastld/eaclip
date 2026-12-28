"""Disposable Apple Silicon Release build check. No Developer ID or publishing."""

import json
from pathlib import Path
import platform
import sys
import tempfile

import macos_release_bundle as release


def verify(stage, target, run):
    # Use the same release profile, resource layout, framework allow-list and
    # disk image recipe as the candidate. Keep this app's identity distinct.
    _, _, _, info = release.plan(release.options(["--output", str(stage / "candidate")]))
    info["CFBundleIdentifier"] = "cc.alinko.eaclip.release-check"
    info["CFBundleDisplayName"] = "EaClip Release Check"
    app = release.assemble(stage, target, info, run)
    codesign = "/usr/bin/codesign"
    run(codesign, "--force", "--sign", "-", "--options", "runtime", "--timestamp=none",
        "--entitlements", release.ENTITLEMENTS, app)
    run(codesign, "--verify", "--deep", "--strict", app)
    binary = app / "Contents/MacOS" / release.EXE
    report = json.loads(run(binary, "--fixture", "--inspect", "--language", "zh-CN",
                            "--type", "text", "--query", "快速复制"))
    if report.get("mode") != "fixture" or report.get("productionHostStarted") is not False:
        raise ValueError("Release fixture isolation check failed")
    if not any(row["item"]["id"] == "fixture-short" for row in report["page"]["rows"]):
        raise ValueError("Release fixture could not find the Chinese query")
    image = stage / "EaClip-Release-Check.dmg"
    release.disk_image(app, image, run)
    run("/usr/bin/hdiutil", "verify", image)
    if image.stat().st_size == 0:
        raise ValueError("Release disk image is empty")
    return image.stat().st_size


if __name__ == "__main__":
    if sys.platform != "darwin" or platform.machine() != "arm64":
        sys.exit("Run on an Apple Silicon Mac")
    if len(sys.argv) != 1:
        sys.exit("The disposable check accepts no signing or output options")
    with tempfile.TemporaryDirectory(prefix="eaclip-release-check-") as folder:
        size = verify(Path(folder), release.HOST / "target/macos-dist-build", release.command)
    print(f"Verified arm64 Release binary, app, icon, fixture and disposable DMG ({size} bytes)")
