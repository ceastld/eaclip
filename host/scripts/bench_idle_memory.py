"""Measure GPUI history memory on Windows and check two warm reopens.

Build the Debug binary in host/ and run python host/scripts/bench_idle_memory.py.
Use --empty to measure the host alone, --small for three small images, or
--duplicates for 30 wide images with identical pixels. The default is 30
distinct wide images. The image cases require Pillow.
The fixture uses an isolated headless core and a real GPUI window.
It excludes clipboard monitoring, sync and the capture worker.
"""

import argparse
import ctypes as ct
from ctypes import wintypes as wt
import http.client
import json
from pathlib import Path
import socket
import subprocess
import tempfile
import time

HOST = Path(__file__).resolve().parents[1]
SCRATCH = HOST.parent / ".tmp"


class MemoryCounters(ct.Structure):
    """PROCESS_MEMORY_COUNTERS_EX2, with private working set on recent Windows."""

    _fields_ = [("cb", wt.DWORD), ("faults", wt.DWORD)] + [
        (name, ct.c_size_t) for name in (
            "peak_ws", "ws", "peak_paged", "paged", "peak_nonpaged", "nonpaged",
            "pagefile", "peak_pagefile", "private", "private_ws",
        )
    ] + [("shared_commit", ct.c_uint64)]


def sample(process, report, phase):
    memory = MemoryCounters(cb=ct.sizeof(MemoryCounters))
    if not ct.windll.psapi.GetProcessMemoryInfo(
        wt.HANDLE(process._handle), ct.byref(memory), memory.cb
    ):
        raise ct.WinError()
    cache = report["contentResources"]
    print(json.dumps({
        "phase": phase,
        "privateWorkingSetMiB": round(memory.private_ws / 2**20, 2) if memory.private_ws else None,
        "privateCommitMiB": round(memory.private / 2**20, 2),
        "visible": len(visible_ids(report)) if report["keyboard"]["visible"] else 0,
        "loaded": cache["loaded"],
        "pending": cache["pending"],
        "imageLoads": cache.get("imageLoads"),
        # Estimated cache cost includes atlas copies. Do not add it to process memory.
        "cacheMiB": round(cache["retainedBytes"] / 2**20, 2),
    }), flush=True)


def visible_ids(report):
    if "qa" not in report:
        return set()
    return {row["itemId"] for row in report["qa"]["list"]["rows"] if row["visible"]}


def wait_report(process, run, port, visible, timeout, after=None, min_elapsed_ms=0):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"Host exited early with code {process.returncode}")
        time.sleep(0.1)
        try:
            report = json.loads((run / "report.json").read_bytes())
        except (FileNotFoundError, PermissionError, json.JSONDecodeError):
            continue  # Reports are rewritten every 500 ms.
        if report["elapsedMs"] < min_elapsed_ms or (after and report["elapsedMs"] <= after["elapsedMs"]):
            continue
        # A truly empty host has no QA content fixture, so no qaIsolation block.
        owner = report.get("qaIsolation")
        if owner and not (owner["pid"] == process.pid and owner["apiPort"] == port
                          and owner["isolated"] and owner["headless"]
                          and Path(owner["dataRoot"]).samefile(run / "data")):
            raise RuntimeError("Unexpected host or data directory")
        hwnd = wt.HWND(report["keyboard"]["hostHwnd"])
        if not ct.windll.user32.IsWindow(hwnd) or bool(ct.windll.user32.IsWindowVisible(hwnd)) != visible:
            continue
        pid = wt.DWORD()
        ct.windll.user32.GetWindowThreadProcessId(hwnd, ct.byref(pid))
        if pid.value != process.pid or not report["isolated"] or report["productionHostStarted"]:
            raise RuntimeError("Unexpected host window")
        if report["keyboard"]["visible"] != visible:
            continue
        if not visible or not owner:
            return report
        page = report["qa"]["list"]
        # A previous paint can still be on disk immediately after showing the HWND.
        if after and not after["keyboard"]["visible"] and page["frameId"] <= after["qa"]["list"]["frameId"]:
            continue
        cache = report["contentResources"]
        screen = visible_ids(report)
        if (page["paintCompleted"] and screen and screen.issubset(cache["readyImageIds"])
                and not cache["pending"]):
            return report
    raise TimeoutError("The expected history window state was not reached")


def post(port, route, payload):
    api = http.client.HTTPConnection("127.0.0.1", port, timeout=3)
    try:
        api.request("POST", route, json.dumps(payload), {"Content-Type": "application/json"})
        if api.getresponse().status != 200:
            raise RuntimeError(f"Test host rejected {route}")
    finally:
        api.close()


def image_fixture(run, small, duplicates=False):
    from PIL import Image
    from PIL.PngImagePlugin import PngInfo

    images = run / "data" / "Image" / "Temp"
    images.mkdir(parents=True)
    items = []
    count, size = (3, (240, 135)) if small else (30, (3360, 460))
    for i in range(count):
        path = images / f"{i}.png"
        metadata = None
        if duplicates:
            # Give each file a distinct content hash while preserving every pixel.
            metadata = PngInfo()
            metadata.add_text("Item", str(i))
        color = (30 if duplicates else 30 + i * 5, 80, 160)
        Image.new("RGB", size, color).save(path, pnginfo=metadata)
        items.append(dict(id=f"qa-image-{i}", imagePath=str(path), kind="ImageClipItem"))
    fixture = run / "fixture.json"
    fixture.write_text(json.dumps(dict(schemaVersion=1, items=items)), encoding="utf-8")
    return fixture


def check_duplicates(report, expected_ids=None):
    cache = report["contentResources"]
    ids = set(cache["readyImageIds"])
    if (report["total"] != 30 or len(ids) < 2 or cache["loaded"] != len(ids)
            or cache["imageLoads"] != len(ids) or cache["pending"]
            or (expected_ids is not None and ids != expected_ids)):
        raise RuntimeError(f"Expected all loaded duplicate rows to stay ready, got {cache}")
    # A 3360x460 image fits a 1024x140 BGRA raster plus an atlas copy.
    # Allow 1 MiB for per-row metadata, less than a second raster.
    if cache["retainedBytes"] >= 1024 * 140 * 4 * 2 + 2**20:
        raise RuntimeError(f"Expected one shared raster, got {cache['retainedBytes']} bytes")
    return ids


def measure(exe, run, small=False, empty=False, seconds=33, duplicates=False):
    (run / "data").mkdir()
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    args = [exe, "--headless", "--test-instance", "--data-root", run / "data",
            "--api-port", str(port), "--report", run / "report.json",
            "--exit-after-ms", str((seconds + 22) * 1000)]
    if not empty:
        args.extend(["--qa-content-fixture", image_fixture(run, small, duplicates)])
    with subprocess.Popen(args, creationflags=subprocess.CREATE_NO_WINDOW) as process:
        try:
            ready = wait_report(process, run, port, True, 10)
            ready = wait_report(process, run, port, True, 3, after=ready)
            sample(process, ready, "visible")
            first_screen = visible_ids(ready)
            loads = ready["contentResources"].get("imageLoads")
            if empty and (ready["total"] or ready["contentResources"]["loaded"]):
                raise RuntimeError("Expected an empty isolated history")
            if not empty and (not first_screen or loads is None or loads < len(first_screen)
                              or (small and len(ready["contentResources"]["readyImageIds"]) != 3)):
                raise RuntimeError("Fixture did not load the expected images")
            if duplicates:
                duplicate_ids = check_duplicates(ready)
            hide = {"host": "clipboard", "action": "hide"}
            post(port, "/api/clip/host-window", hide)
            report = wait_report(process, run, port, False, 3, after=ready)
            hidden_ms = report["elapsedMs"]
            for elapsed in sorted({min(3, seconds), min(13, seconds), seconds}):
                target_ms = hidden_ms + elapsed * 1000
                time.sleep(max(0, target_ms - report["elapsedMs"]) / 1000)
                report = wait_report(process, run, port, False, 3, after=report, min_elapsed_ms=target_ms)
                sample(process, report, f"hidden-{elapsed}s")
                if duplicates:
                    check_duplicates(report, duplicate_ids)
            for attempt in (1, 2):
                post(port, "/api/debug/window-chrome/open", {})
                report = wait_report(process, run, port, True, 5, after=report)
                # Allow another maintenance pass to expose delayed prefetch work.
                report = wait_report(process, run, port, True, 3, after=report)
                sample(process, report, f"reopened-{attempt}")
                if duplicates:
                    check_duplicates(report, duplicate_ids)
                if visible_ids(report) != first_screen or report["contentResources"].get("imageLoads") != loads:
                    raise RuntimeError("Reopening changed the first screen or reloaded images")
                post(port, "/api/clip/host-window", hide)
                report = wait_report(process, run, port, False, 3, after=report)
            if process.wait(timeout=22) != 0:
                raise RuntimeError("Host shutdown failed")
        finally:
            if process.poll() is None:
                process.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=HOST / "target/debug/cliphost-gpui.exe")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--small", action="store_true", help="Use three 240x135 images")
    mode.add_argument("--empty", action="store_true", help="Use empty history without any image fixture")
    mode.add_argument("--duplicates", action="store_true", help="Check pixel sharing across 30 distinct PNG files")
    parser.add_argument("--seconds", type=int, default=33, help="Time to keep the window hidden (default 33)")
    options = parser.parse_args()
    if not 1 <= options.seconds <= 550:
        parser.error("--seconds must be between 1 and 550")
    SCRATCH.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=SCRATCH, prefix="idle-memory-") as directory:
        measure(options.exe.resolve(strict=True), Path(directory), options.small, options.empty,
                options.seconds, options.duplicates)
