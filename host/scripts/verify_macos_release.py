"""Exercise a disposable Apple Silicon install without distribution credentials."""

from contextlib import closing
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import sqlite3
import subprocess
import sys
import tempfile
import time

import macos_release_bundle as release


HDIUTIL = "/usr/bin/hdiutil"
DITTO = "/usr/bin/ditto"
CODESIGN = "/usr/bin/codesign"
HISTORY_TEXT = "EaClip upgrade check"
HISTORY_ID = "ea9f890854d74a10a2691bc1af845ce1"


def sign_local(app, run):
    run(CODESIGN, "--force", "--sign", "-", "--options", "runtime", "--timestamp=none",
        "--entitlements", release.ENTITLEMENTS, app)
    run(CODESIGN, "--verify", "--deep", "--strict", app)


def check_volume(mount):
    if not mount.is_mount() or not os.statvfs(mount).f_flag & os.ST_RDONLY:
        raise ValueError("Expected a read-only mount at the requested location")
    if os.readlink(mount / "Applications") != "/Applications":
        raise ValueError("Unexpected Applications shortcut in DMG")


def copy_image(image, destination, run):
    # Keep the mount outside the staging tree. Even a failed detach must
    # never put a mounted filesystem inside TemporaryDirectory.cleanup().
    mount = Path(tempfile.mkdtemp(prefix="eaclip-mount-")).resolve()
    try:
        run(HDIUTIL, "attach", "-readonly", "-nobrowse", "-mountpoint", mount, image)
        try:
            check_volume(mount)
            source = mount / "EaClip.app"
            if source.is_symlink() or not source.is_dir() or os.path.lexists(destination):
                raise ValueError("Expected a standalone app and a fresh destination")
            run(DITTO, source, destination)
        finally:
            run(HDIUTIL, "detach", mount)
    finally:
        # hdiutil can remove the empty mount point on detach.
        if mount.exists() and not mount.is_mount():
            mount.rmdir()


def fingerprint(app):
    result = {}
    for relative in ("Contents/Info.plist", "Contents/Resources/EaClip.icns",
                     "Contents/MacOS/" + release.EXE):
        path = app / relative
        if not path.is_file() or path.resolve() != path:
            raise ValueError(f"Missing or redirected bundle member: {relative}")
        with path.open("rb") as fp:
            result[relative] = hashlib.file_digest(fp, "sha256").hexdigest()
    return result


def check_bundle(app, expected, run):
    if fingerprint(app) != expected:
        raise ValueError("The installed app differs from the signed source")
    release.check_macho(app / "Contents/MacOS" / release.EXE)
    run(CODESIGN, "--verify", "--deep", "--strict", app)


def launch(sandbox, binary, *args):
    # Start outside the checkout. The fixture and headless test host cannot
    # share the product library, user preferences, real clipboard or API port.
    env = dict(os.environ, HOME=str(sandbox), CFFIXED_USER_HOME=str(sandbox),
               CLIPHOST_GPUI_TEST_ROOT=str(sandbox), CLIPHOST_GPUI_ISOLATED="1",
               RUSTSHOT_DATA_DIR=str(sandbox / "capture"))
    return subprocess.run([binary, *args], check=True, cwd=sandbox, env=env,
                          stdout=subprocess.PIPE, timeout=60).stdout


def check_preview(sandbox, binary, start):
    args = ("--fixture", "--language", "zh-CN", "--type", "text", "--query", "快速复制")
    report = json.loads(start(sandbox, binary, *args, "--inspect"))
    if (report.get("mode") != "fixture" or report.get("productionHostStarted") is not False
            or report.get("captureLanguage") != "zh-CN" or report.get("editMenu") != "编辑"
            or not any(row["item"]["id"] == "fixture-short" for row in report["page"]["rows"])):
        raise ValueError("The installed app failed its isolated clipboard and RustShot query")
    path = sandbox / "preview.json"
    start(sandbox, binary, *args, "--no-focus", "--exit-after-ms", "5000", "--report", path)
    view = json.loads(path.read_bytes())
    if (view.get("mode") != "fixture" or view.get("isolated") is not True
            or view.get("productionHostStarted") is not False or view.get("nativeHostStarted") is not False
            or view.get("error") or view.get("language") != "zh-CN" or view.get("query") != "快速复制"
            or not all(view.get(key, 0) > 0 for key in ("viewRenderCount", "rowsBuilt", "returnedRows"))
            or not any(row["width"] > 0 and row["height"] > 0 for row in view.get("rowBounds", []))):
        raise ValueError("No isolated GPUI search result rendered from the installed app")


def history_row():
    # Synthetic ClipRecord::new_text, including its BLAKE3("text:" + body) hash.
    now = datetime.now(timezone.utc)
    digest = "5eeb4c17db4c76b7b9bda629c9ae9dd15a5db497123c95c117b699a55a80802c"
    item = dict(id=HISTORY_ID, kind="TextClipItem", bodyText=HISTORY_TEXT, filePaths=[], isTop=False,
                createTime=now.isoformat(), updateTime=now.isoformat(), sourceProcessName="EaClip QA",
                contentHash=digest, usageCount=0)
    ms = int(now.timestamp() * 1000)
    return HISTORY_ID, item["kind"], HISTORY_TEXT, ms, ms, item["sourceProcessName"], digest, json.dumps(item)


def check_library(sandbox, binary, phase, start):
    root = sandbox / "隔离数据"
    db = root / "userdata.db"
    initial = phase == "first"
    if os.path.lexists(root) == initial or root.resolve() != root:
        raise ValueError(f"Unexpected data directory before {phase}")
    report = sandbox / f"{phase}.json"
    start(sandbox, binary, "--test-instance", "--headless", "--api-port", "0",
          "--data-root", root, "--query", HISTORY_TEXT, "--exit-after-ms", "5000", "--report", report)
    view = json.loads(report.read_bytes())
    if (view.get("mode") != "live" or view.get("nativeHostStarted") is not True
            or view.get("isolated") is not True or view.get("productionHostStarted") is not False
            or view.get("error") or not db.is_file() or db.resolve() != db):
        raise ValueError(f"Isolated clipboard host did not start during {phase}")
    # Only the new disposable database created above can receive the test row.
    with closing(sqlite3.connect(db.as_uri() + ("?mode=rw" if initial else "?mode=ro"), uri=True)) as con:
        if con.execute("PRAGMA quick_check").fetchall() != [("ok",)]:
            raise ValueError(f"History integrity check failed during {phase}")
        if initial:
            with con:
                con.execute("""INSERT INTO clip_item
                    (id,kind,body_text,create_time,update_time,source_process,content_hash,extra_json)
                    VALUES (?,?,?,?,?,?,?,?)""", history_row())
        else:
            row = con.execute("SELECT body_text,extra_json FROM clip_item WHERE id=?", (HISTORY_ID,)).fetchone()
            if not row or row[0] != HISTORY_TEXT or json.loads(row[1])["bodyText"] != HISTORY_TEXT:
                raise ValueError(f"Database text did not survive {phase}")
            # Auto-scroll may clear the selection on hide. Require the actual
            # query result in both states, and reject a different selected ID.
            selected = view.get("selectedIds")
            active = view.get("historyReturnTop", {}).get("activeId")
            match = view.get("isolatedHistoryFirstId") == HISTORY_ID
            valid_selection = (selected == [] and active == "") or (selected == [HISTORY_ID] and active == HISTORY_ID)
            print(f"History {phase}: database matched, rows={view.get('returnedRows')}, "
                  f"ID matched={match}, query matched={view.get('query') == HISTORY_TEXT}, "
                  f"selection cleared={selected == []}, selection valid={valid_selection}, "
                  f"visible={view.get('keyboard', {}).get('visible')}, elapsed={view.get('elapsedMs')} ms", flush=True)
            if not match or view.get("returnedRows") != 1 or view.get("query") != HISTORY_TEXT:
                raise ValueError(f"Unexpected clipboard search result during {phase}")
            if not valid_selection:
                raise ValueError(f"Unexpected clipboard selection during {phase}")


def verify_disk_image(image, run):
    # A newly created image can still be held briefly by diskimages-helper.
    # Verify the same file before any attach. Never retry a checksum failure.
    delays = iter((1, 3))
    while True:
        try:
            run(HDIUTIL, "verify", image)
            return
        except subprocess.CalledProcessError as error:
            detail = error.stderr or ""
            if detail:
                print(detail.rstrip(), file=sys.stderr, flush=True)
            pause = next(delays, None)
            if pause is None or "Resource temporarily unavailable" not in detail:
                raise
            time.sleep(pause)


def preview_build(env):
    """A separate, unnotarized preview. Never change the normal disposable probe."""
    number = env.get("EACLIP_PREVIEW_BUILD", "")
    if not number:
        return None
    if (env.get("GITHUB_EVENT_NAME") != "workflow_dispatch"
            or env.get("GITHUB_REF") != "refs/heads/codex/macos-probe"
            or not re.fullmatch("age1[a-z0-9]{58}", env.get("EACLIP_TEST_RECIPIENT", ""))
            or not re.fullmatch("[1-9][0-9]{0,3}", number)):
        raise ValueError("Expected a numbered manual preview with an encryption recipient")
    return int(number)


def verify(stage, target, run, start=launch, *, preview=None):
    stage = stage.resolve(strict=True)
    _, _, _, info = release.plan(release.options(["--output", str(stage / "candidate")]))
    if preview is None:
        info["CFBundleIdentifier"] = "cc.alinko.eaclip.release-check"
        info["CFBundleDisplayName"] = "EaClip Release Check"
    else:
        if type(preview) is not int or not 1 <= preview <= 9999:
            raise ValueError("Invalid preview build")
        info["CFBundleIdentifier"] = "cc.alinko.eaclip.preview"
        info["CFBundleDisplayName"] = "EaClip"
        info["CFBundleVersion"] = str(preview)
        print("EaClip experimental preview · ad hoc · unnotarized", info["CFBundleShortVersionString"],
              "build", preview, info["CFBundleIdentifier"], flush=True)
    app = release.assemble(stage, target, info, run)
    sign_local(app, run)
    original = fingerprint(app)
    image = stage / "EaClip-Release-Check.dmg"
    release.disk_image(app, image, run)
    verify_disk_image(image, run)
    if image.stat().st_size == 0:
        raise ValueError("Release disk image is empty")

    sandbox = stage / "Isolated home"
    sandbox.mkdir()
    install = stage / "模拟安装 Applications" / app.name
    install.parent.mkdir()
    copy_image(image, install, run)
    check_bundle(install, original, run)
    binary = install / "Contents/MacOS" / release.EXE
    check_preview(sandbox, binary, start)
    check_library(sandbox, binary, "first", start)
    check_library(sandbox, binary, "reopen", start)
    print("Installed the read-only DMG in isolation, detached it and rendered a Chinese GPUI search result.")

    # Exercise replacement with the other supported archive format. Only the
    # build number changes. This does not simulate a historical schema change.
    upgrade = stage / "upgrade" / app.name
    upgrade.parent.mkdir()
    run(DITTO, app, upgrade)
    info["CFBundleVersion"] = str(int(info["CFBundleVersion"]) + 1)
    (upgrade / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    sign_local(upgrade, run)
    updated = fingerprint(upgrade)
    archive = stage / "EaClip-Upgrade-Check.zip"
    release.zip_app(upgrade, archive, run)
    unpacked = stage / "unpacked"
    unpacked.mkdir()
    run(DITTO, "-x", "-k", archive, unpacked)
    check_bundle(unpacked / app.name, updated, run)

    previous = stage / "previous.app"
    install.rename(previous)
    (unpacked / app.name).rename(install)
    check_bundle(install, updated, run)
    check_library(sandbox, binary, "replacement", start)
    install.rename(unpacked / app.name)
    previous.rename(install)
    check_bundle(install, original, run)
    check_library(sandbox, binary, "rollback", start)
    print("The installed app reopened an isolated clipboard record after ZIP replacement and DMG rollback.")
    return image.stat().st_size


def device_test(image, env, run):
    """Only a manual probe can export the verified image, encrypted to one recipient."""
    key = env.get("EACLIP_TEST_RECIPIENT")
    if not key:
        return
    if (env.get("GITHUB_EVENT_NAME") != "workflow_dispatch"
            or env.get("GITHUB_REF") != "refs/heads/codex/macos-probe"
            or not re.fullmatch("age1[a-z0-9]{58}", key)):
        raise ValueError("Expected a manual device test and an age public key")
    destination = Path(env["RUNNER_TEMP"]) / "EaClip-test.dmg.age"
    if not destination.is_absolute() or os.path.lexists(destination):
        raise ValueError("Expected a fresh runner output")
    with image.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    run("age", "-r", key, "-o", destination, image)
    with destination.open("rb") as stream:
        if stream.readline(64) != b"age-encryption.org/v1\n":
            raise ValueError("Expected an encrypted age file")
    print("Device test DMG SHA-256", digest)


if __name__ == "__main__":
    if sys.platform != "darwin" or platform.machine() != "arm64":
        sys.exit("Run on an Apple Silicon Mac")
    if len(sys.argv) != 1:
        sys.exit("The disposable check accepts no signing or output options")
    with tempfile.TemporaryDirectory(prefix="eaclip-release-check-") as folder:
        size = verify(Path(folder), release.HOST / "target/macos-dist-build", release.command,
                      preview=preview_build(os.environ))
        device_test(Path(folder) / "EaClip-Release-Check.dmg", os.environ, release.command)
    print(f"Verified arm64 Release binary, app, icon, fixture and disposable DMG ({size} bytes)")
