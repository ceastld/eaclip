"""Mirror pinned local OCR resources into a stable, non-latest CNB Release.

The app uses CNB first and the unchanged pinned upstream as fallback. Only
the one-time migration can read old mirror bytes; clients never need Bitiful.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import zipfile
from urllib.request import Request

from mirror_cnb_release import Asset, CNB_SITE, MirrorError, PUBLIC, asset, https_url, mirror_assets, verify_public

TAG = "ocr-cpu-api24-v1"
PREFIX = f"{CNB_SITE}/download/{TAG}/"
MANIFEST_DIR = Path(__file__).resolve().parents[1] / "crates/rustshot/dependencies"
# Migration sources of the current exact bytes, not customer download URLs.
LEGACY_MIGRATION = {
    "onnxruntime-win-x64-1.24.4-runtime.zip": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-tiny-1/runtime/v1.24.4/onnxruntime-win-x64-1.24.4-runtime.zip",
    "ppocrv6-tiny-det.onnx": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-tiny-1/models/ppocrv6-tiny-pinned-1/det.onnx",
    "cls.onnx": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-tiny-1/models/ppocrv6-tiny-pinned-1/cls.onnx",
    "ppocrv6-tiny-rec.onnx": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-tiny-1/models/ppocrv6-tiny-pinned-1/rec.onnx",
    "ppocrv6_tiny_dict.txt": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-tiny-1/models/ppocrv6-tiny-pinned-1/ppocrv6_tiny_dict.txt",
    "LICENSE-PaddleOCR.txt": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-tiny-1/models/ppocrv6-tiny-pinned-1/LICENSE-PaddleOCR.txt",
    "ppocrv6-small-det.onnx": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-small-1/models/ppocrv6-small-pinned-1/det.onnx",
    "ppocrv6-small-rec.onnx": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-small-1/models/ppocrv6-small-pinned-1/rec.onnx",
    "ppocrv6_dict.txt": "https://s3.bitiful.net/quicker-pkgs/rustshot/dependencies/cpu-api24-small-1/models/ppocrv6-small-pinned-1/ppocrv6_dict.txt"
}
BODY = (
    "Pinned OCR runtime and PaddlePaddle PP-OCRv6 Tiny/Small resources. "
    "The compact ONNX Runtime ZIP retains its MIT license and third-party notices. "
    "The PaddleOCR license accompanies the models and dictionaries. "
    "[Upstream provenance and notices](https://github.com/ceastld/eaclip/blob/main/host/crates/rustshot/THIRD_PARTY_NOTICES.md). "
    "This independently versioned resource release is not an EaClip application update."
)


def load_specs():
    resources = {}
    runtime_members = None
    for manifest_name in ("ppocr-cpu.json", "ppocr-small-cpu.json", "ppocr-table-cpu.json"):
        info = json.loads((MANIFEST_DIR / manifest_name).read_text(encoding="utf-8"))
        if "runtime" in info:
            runtime = info["runtime"]
            if runtime_members is not None and runtime_members != runtime["files"]:
                raise MirrorError("OCR profiles disagree on runtime members")
            runtime_members = runtime["files"]
            rows = [runtime["archive"]]
        else:
            rows = []
        rows += [info["models"][kind] for kind in
                 ("detection", "classification", "recognition", "dictionary", "license")
                 if kind in info["models"]]
        for item in rows:
            if not item["url"].startswith(PREFIX):
                raise MirrorError("OCR dependency is not pinned to the intended public CNB release")
            name = item["url"].removeprefix(PREFIX)
            if not re.fullmatch(r"[A-Za-z0-9._-]+", name) or name not in LEGACY_MIGRATION:
                raise MirrorError("Unexpected CNB OCR attachment name")
            if not re.fullmatch(r"[0-9a-f]{64}", item["sha256"]) or not 0 < item["bytes"] <= 100_000_000:
                raise MirrorError("Invalid OCR asset identity")
            if not item.get("upstream_url"):
                raise MirrorError("Missing independent pinned upstream")
            https_url(item["upstream_url"])
            previous = resources.setdefault(name, item)
            if previous != item:
                raise MirrorError("Conflicting OCR asset identity")
    if set(resources) != set(LEGACY_MIGRATION) or not runtime_members:
        raise MirrorError("Incomplete OCR CNB resource set")
    return resources, runtime_members


def fetch(url, target, size, digest):
    https_url(url)
    h = hashlib.sha256()
    received = 0
    try:
        with PUBLIC.open(Request(url, headers={"User-Agent": "eaclip-ocr-mirror/1.0",
                                                "Accept-Encoding": "identity"}), timeout=90) as src, target.open("xb") as dst:
            while block := src.read(1024 * 1024):
                received += len(block)
                if received > size:
                    raise MirrorError("Source larger than pinned OCR asset")
                h.update(block)
                dst.write(block)
        if received != size or h.hexdigest() != digest:
            raise MirrorError("OCR source size or digest differs")
    except Exception:
        target.unlink(missing_ok=True)
        raise


def compact_runtime(upstream, target, members, expected):
    with zipfile.ZipFile(upstream) as src, zipfile.ZipFile(target, "x", zipfile.ZIP_DEFLATED, compresslevel=9) as dst:
        for member in members:
            entry = src.getinfo(member["member"])
            if entry.file_size != member["bytes"]:
                raise MirrorError("Unexpected ONNX Runtime member size")
            data = src.read(entry)
            if hashlib.sha256(data).hexdigest() != member["sha256"]:
                raise MirrorError("Unexpected ONNX Runtime member digest")
            out = zipfile.ZipInfo(entry.filename, entry.date_time)
            out.external_attr = entry.external_attr
            out.compress_type = zipfile.ZIP_DEFLATED
            dst.writestr(out, data, compresslevel=9)
    return asset(target, expected[0], expected[1])


def stage(name, item, members, directory):
    target = directory / name
    if item.get("upstream_bytes"):
        # Reuse the compact archive only when its exact existing digest matches.
        # If the former public mirror is gone, derive the fixed compact package
        # from the pinned official archive and require the same frozen bytes.
        try:
            fetch(LEGACY_MIGRATION[name], target, item["bytes"], item["sha256"])
        except Exception:
            upstream = directory / "official-onnxruntime.zip"
            fetch(item["upstream_url"], upstream, item["upstream_bytes"], item["upstream_sha256"])
            compact_runtime(upstream, target, members, (name, item["sha256"]))
    else:
        try:
            fetch(item["upstream_url"], target, item["bytes"], item["sha256"])
        except Exception:
            fetch(LEGACY_MIGRATION[name], target, item["bytes"], item["sha256"])
    result = asset(target, name, item["sha256"])
    if result.size != item["bytes"]:
        raise MirrorError("OCR asset size mismatch")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--verify-only", action="store_true")
    args = parser.parse_args()
    token = os.environ.get("CNB_RELEASE_TOKEN")
    if not args.verify_only and not token:
        parser.error("OCR mirroring requires CNB_RELEASE_TOKEN")
    try:
        specs, members = load_specs()
        missing = []
        for name, item in specs.items():
            expected = Asset(Path(name), name, item["bytes"], item["sha256"])
            if verify_public(item["url"], expected):
                print(f"verified: {name} ({expected.size} bytes) SHA-256 {expected.sha256}", flush=True)
            else:
                if args.verify_only:
                    raise MirrorError(f"CNB OCR attachment missing: {name}")
                missing.append((name, item))
        if missing:
            with tempfile.TemporaryDirectory(prefix="eaclip-ocr-mirror-") as directory:
                staged = [stage(name, item, members, Path(directory)) for name, item in missing]
                # empty latest => the resource release never becomes the latest app.
                list(mirror_assets(staged, token, TAG, "", "EaClip pinned OCR resources (CPU API 24)",
                                   False, release_body=BODY))
        print(f"All {len(specs)} pinned CNB OCR resources verified.", flush=True)
    except (MirrorError, OSError, ValueError, KeyError, TypeError, RuntimeError) as error:
        print(f"OCR mirror failed: {error if isinstance(error, MirrorError) else type(error).__name__}", file=sys.stderr)
        return 1
    return 0

if __name__ == "__main__":
    sys.exit(main())
