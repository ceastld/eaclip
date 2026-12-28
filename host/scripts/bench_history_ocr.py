"""Windows OCR benchmark. Run with py -3.13 host/scripts/bench_history_ocr.py (Pillow).

The default measures the interactive file command including process startup.
For the background path, build 'cargo build -p cliphost-gpui --example history_ocr_bench'
in host/ and pass --worker host/target/debug/examples/history_ocr_bench.exe.
Each case then reuses one process. Wall time covers decode and OCR only.
CPU and peak memory refer to the measured process. Hits count recognized copies
of each marker, capped at the number drawn per image.
"""

import argparse
import ctypes as ct
from ctypes import wintypes as wt
import json
import os
from pathlib import Path
import struct
from statistics import median
import subprocess
from tempfile import TemporaryDirectory
from time import perf_counter
import unicodedata

from PIL import Image, ImageDraw, ImageFont


DEFAULT_EXE = Path(__file__).resolve().parents[2] / ".dev/cliphost-gpui/cliphost-gpui.exe"
CASES = [
    (200, 24, "strip"),
    (250, 32, "strip"),
    (960, 1080, "sparse"),
    (1920, 1080, "sparse"),
    (2560, 1536, "sparse"),
    (3840, 2160, "sparse"),
    (1920, 1080, "dense"),
    (1920, 1080, "blank"),
]


class MemoryCounters(ct.Structure):
    _fields_ = [("cb", wt.DWORD), ("faults", wt.DWORD)] + [
        (name, ct.c_size_t) for name in (
            "peak_ws", "ws", "peak_paged", "paged", "peak_nonpaged", "nonpaged",
            "commit", "peak_commit",
        )
    ]


def usage(handle):
    kernel = ct.WinDLL("kernel32", use_last_error=True)
    psapi = ct.WinDLL("psapi", use_last_error=True)
    kernel.GetProcessTimes.argtypes = [wt.HANDLE] + [ct.POINTER(wt.FILETIME)] * 4
    psapi.GetProcessMemoryInfo.argtypes = [wt.HANDLE, ct.POINTER(MemoryCounters), wt.DWORD]
    times = [wt.FILETIME() for _ in range(4)]
    memory = MemoryCounters(cb=ct.sizeof(MemoryCounters))
    if not kernel.GetProcessTimes(handle, *times):
        raise ct.WinError(ct.get_last_error())
    if not psapi.GetProcessMemoryInfo(handle, memory, memory.cb):
        raise ct.WinError(ct.get_last_error())
    cpu_ms = sum((t.dwHighDateTime << 32) + t.dwLowDateTime for t in times[2:]) / 10000
    return cpu_ms, memory.peak_ws / 2**20, memory.peak_commit / 2**20


def fixture(directory, width, height, kind):
    path = directory / f"{width}x{height}-{kind}.png"
    image = Image.new("RGB", (width, height), "white")
    draw = ImageDraw.Draw(image)
    font = ImageFont.truetype(str(Path(os.environ["WINDIR"]) / "Fonts/msyh.ttc"), min(24, height * 2 // 3))
    if kind == "strip":
        centers = [(width // 2, height // 2)]
    elif kind == "sparse":
        centers = [(width * n // 4, height * n // 4) for n in (1, 2, 3)]
    elif kind == "dense":
        centers = [(x, y) for y in range(24, height - 16, 36) for x in range(240, width, 480)]
    else:
        centers = []
    for i, pos in enumerate(centers):
        label = "剪贴板 Search" + (f" {i + 1:03d}" if kind == "dense" else "")
        draw.text(pos, label, font=font, anchor="mm", fill="black")
    image.save(path)
    return path, len(centers)


def measure(exe, path):
    args = [exe, "--ocr-file", path, "--ocr-provider", "windows"]
    start = perf_counter()
    with subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                          stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW) as proc:
        try:
            data, _ = proc.communicate(timeout=30)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            raise
        elapsed = (perf_counter() - start) * 1000
        if proc.returncode:
            raise RuntimeError(f"{path.stem} failed with exit code {proc.returncode}")
        metrics = usage(proc._handle)
    receipt = json.loads(data)
    if receipt["kind"] != "ocr" or receipt["provider"] != "windows":
        raise RuntimeError("Unexpected OCR response")
    text = "".join(unicodedata.normalize("NFKC", receipt["text"]).casefold().split())
    return elapsed, *metrics, text.count("剪贴板"), text.count("search"), bool(text)


def measure_worker(exe, path, rounds):
    data = path.read_bytes()
    results = []
    with subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          creationflags=subprocess.CREATE_NO_WINDOW) as proc:
        try:
            previous = usage(proc._handle)[0]
            for _ in range(rounds):
                proc.stdin.write(struct.pack("<I", len(data)) + data)
                proc.stdin.flush()
                sample = json.loads(proc.stdout.readline())
                cpu, ws, commit = usage(proc._handle)
                if sample["ok"]:
                    results.append((sample["ms"], cpu - previous, ws, commit,
                                    sample["zh"], sample["en"], sample["nonempty"]))
                previous = cpu
        finally:
            proc.stdin.write(bytes(4))
            proc.stdin.flush()
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--exe", type=Path, default=DEFAULT_EXE)
    mode.add_argument("--worker", type=Path)
    parser.add_argument("--rounds", type=int, default=3)
    options = parser.parse_args()
    exe = (options.worker or options.exe).resolve()
    if options.rounds < 1 or not exe.is_file():
        parser.error("Provide a valid executable and a positive --rounds")
    with TemporaryDirectory(prefix="eaclip-ocr-") as directory:
        cases = [fixture(Path(directory), *case) for case in CASES]
        print(f"{options.rounds} runs per case. Wall and CPU in ms, peak memory in MiB.")
        print("case                  wall_med wall_max cpu_avg peak_ws peak_commit  zh_hit  en_hit nonempty")
        for path, copies in cases:
            results = (measure_worker(exe, path, options.rounds) if options.worker else
                       [measure(exe, path) for _ in range(options.rounds)])
            if len(results) != options.rounds:
                print(f"{path.stem:21} {options.rounds - len(results)} skipped or failed")
                continue
            wall, cpu, ws, commit, zh, en, nonempty = zip(*results)

            def hit(counts):
                if not copies:
                    return "-"
                return f"{sum(min(n, copies) for n in counts) / (copies * len(counts)):.1%}"

            print(f"{path.stem:21} {median(wall):8.1f} {max(wall):8.1f} {sum(cpu)/len(cpu):7.1f}"
                  f" {max(ws):7.1f} {max(commit):11.1f} {hit(zh):>7} {hit(en):>7} {sum(nonempty):8}")


if __name__ == "__main__":
    main()
