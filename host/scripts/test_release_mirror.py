"""Exercise the real release uploader against a disposable loopback bucket."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import unittest
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from rust_release_assets import AssetValidationError
from verify_mirror_source import verify


ROOT = Path(__file__).resolve().parents[2]
TAG = "rust-v0.32.16"
STEM = "eaclip-0.32.16-windows-x64"
ZIP = STEM + ".zip"
EXE = STEM + "-setup.exe"
INFO = STEM + ".build-info.json"
SUMS = STEM + ".SHA256SUMS.txt"
SETUP_SUM = STEM + "-setup.sha256"


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


class MirrorTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.assets = self.root / "assets"
        self.assets.mkdir()
        with zipfile.ZipFile(self.assets / ZIP, "w") as package:
            package.writestr("sample.txt", "fixture")
        (self.assets / EXE).write_bytes(b"installer fixture")
        (self.assets / INFO).write_text(json.dumps({
            "product": "ClipHost Rust", "version": "0.32.16.0", "architecture": "x64",
            "target": "x86_64-pc-windows-msvc", "renderer": "gpui", "profile": "release",
            "embeddedFrontend": False,
        }), encoding="utf-8")
        for checksum, files in [(SUMS, [ZIP, INFO]), (SETUP_SUM, [EXE])]:
            (self.assets / checksum).write_text(
                "".join(f"{digest(self.assets / name)}  {name}\n" for name in files), encoding="utf-8")

    def test_preflight_checks_public_release_and_frozen_bytes(self):
        base = f"https://github.com/ceastld/eaclip/releases/download/{TAG}"
        release = {"tag_name": TAG, "prerelease": False, "draft": False, "assets": [
            {"name": f.name, "state": "uploaded", "size": f.stat().st_size,
             "digest": "sha256:" + digest(f), "browser_download_url": f"{base}/{f.name}"}
            for f in self.assets.iterdir()
        ]}
        self.assertEqual(len(verify(release, self.assets, TAG)), 5)
        for changed in ({"draft": True}, {"prerelease": True}, {"tag_name": "rust-v0.32.17"},
                        {"assets": release["assets"][:-1]}):
            with self.assertRaises((ValueError, AssetValidationError)):
                verify(dict(release, **changed), self.assets, TAG)
        release["assets"][0]["digest"] = "sha256:" + "0" * 64
        with self.assertRaises(AssetValidationError):
            verify(release, self.assets, TAG)

    @unittest.skipUnless(shutil.which("pwsh") and shutil.which("dotnet"), "requires PowerShell 7 and .NET")
    def test_parallel_transfers_readback_and_resume(self):
        stored, puts = {}, []
        both_payloads = threading.Barrier(2, timeout=15)

        class Bucket(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def reply(self, status, data=b""):
                self.send_response(status)
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def do_GET(self):
                name = self.path.rsplit("/", 1)[-1]
                self.reply(200 if name in stored else 404, stored.get(name, b""))

            def do_PUT(self):
                name = self.path.split("?")[0].rsplit("/", 1)[-1]
                puts.append(name)
                data = self.rfile.read(int(self.headers["Content-Length"]))
                # The SDK sends each small fixture as a single signed S3 chunk.
                header, _, payload = data.partition(b"\r\n")
                if b";chunk-signature=" in header:
                    data = payload[:int(header.split(b";")[0], 16)]
                if name in (ZIP, EXE):
                    # Neither payload can succeed with a serial uploader.
                    both_payloads.wait()
                if name == SETUP_SUM and puts.count(SETUP_SUM) == 1:
                    return self.reply(503)
                stored[name] = data
                # The service persisted the ZIP, but its acknowledgement was lost.
                self.reply(503 if name == ZIP else 200)

        server = ThreadingHTTPServer(("127.0.0.1", 0), Bucket)
        self.addCleanup(server.server_close)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.shutdown)
        endpoint = f"http://127.0.0.1:{server.server_port}"
        scripts = self.root / "host/scripts"
        scripts.mkdir(parents=True)
        publish = "Publish-GitHubAssetsToBitiful.ps1"
        shutil.copy(ROOT / "host/scripts" / publish, scripts)
        helper = "BitifulPublication.ps1"
        source = (ROOT / "host/scripts" / helper).read_text(encoding="utf-8")
        public = "https://quicker-pkgs.s3.bitiful.net"
        self.assertEqual(source.count(public), 1)
        (scripts / helper).write_text(source.replace(public, endpoint + "/test-bucket"), encoding="utf-8")
        tool = self.root / "tools/BitifulUpload"
        tool.mkdir(parents=True)
        for name in ("Program.cs", "BitifulUpload.csproj"):
            shutil.copy(ROOT / "tools/BitifulUpload" / name, tool)
        (self.root / "scripts").mkdir()
        (self.root / "scripts/bitiful-cliphost.defaults.json").write_text(json.dumps({
            "endpointUrl": endpoint, "region": "us-east-1", "bucketName": "test-bucket",
        }), encoding="utf-8")

        def run(attempt):
            output = self.root / str(attempt)
            return subprocess.run([
                "pwsh", "-NoProfile", "-File", str(scripts / publish), "-AssetDirectory", str(self.assets),
                "-Version", "0.32.16", "-Architectures", "x64", "-IncludeInstallers",
                "-OutputDirectory", str(output),
            ], env=dict(os.environ, BITIFUL_ENDPOINT_URL=endpoint, BITIFUL_BUCKET_NAME="test-bucket",
                        BITIFUL_ACCESS_KEY="fixture", BITIFUL_SECRET_KEY="fixture", BITIFUL_REGION="us-east-1",
                        NO_PROXY="127.0.0.1", NuGetAudit="false"),
                cwd=self.root, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120)

        first = run(1)
        self.assertNotEqual(first.returncode, 0)
        self.assertCountEqual(puts[:2], [ZIP, EXE], first.stdout + first.stderr)
        self.assertEqual(puts.count(SETUP_SUM), 1, first.stdout + first.stderr)
        self.assertEqual(puts.count(ZIP), 1)
        partial = json.loads((self.root / "1/bitiful-assets.json").read_text(encoding="utf-8"))
        self.assertCountEqual([item["remoteKey"].rsplit("/", 1)[-1] for item in partial["files"]],
                              [ZIP, EXE, INFO, SUMS])
        second = run(2)
        self.assertEqual(second.returncode, 0, second.stdout + second.stderr)
        self.assertCountEqual(puts, [ZIP, EXE, INFO, SUMS, SETUP_SUM, SETUP_SUM])
        receipt = json.loads((self.root / "2/bitiful-assets.json").read_text(encoding="utf-8"))
        self.assertEqual(len(receipt["files"]), 5)
        self.assertEqual(sum(item["status"] == "already-present" for item in receipt["files"]), 4)
        self.assertEqual(stored, {file.name: file.read_bytes() for file in self.assets.iterdir()})
        before = puts.copy()
        complete = run(3)
        self.assertEqual(complete.returncode, 0, complete.stdout + complete.stderr)
        self.assertEqual(puts, before)
        stored[EXE] = b"conflict"
        del stored[ZIP]
        self.assertNotEqual(run(4).returncode, 0)
        self.assertEqual(puts, before, "a conflict must stop all writes before the first PUT")
