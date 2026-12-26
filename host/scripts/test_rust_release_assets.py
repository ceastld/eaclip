"""Offline contracts for optional standalone CLI assets. No network, uploads or real executables."""
from contextlib import redirect_stdout, redirect_stderr
import hashlib
import io
import json
from pathlib import Path
import stat
import tempfile
import unittest
from unittest.mock import patch
import warnings
import zipfile

import rust_release_assets as assets


VERSION = "1.2.3"
ARCHES = ("x64", "arm64")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def records(files):
    return [dict(name=name, sizeBytes=len(data), sha256=sha(data)) for name, data in files.items()]


def stem(arch):
    return f"eaclip-{VERSION}-windows-{arch}"


def runtime(arch):
    return {"vcruntime140.dll": arch.encode(), "msvcp140.dll": b"other runtime"}


def portable(directory, arch, *, installer=False, embedded_cli=False, ocr=False):
    base = stem(arch)
    payload = {"cliphost-app.exe": b"host", **runtime(arch)}
    if ocr:
        payload.update({"onnxruntime.dll": b"model runtime", "onnxruntime_providers_shared.dll": b"providers",
                        "LICENSE-ONNXRuntime.txt": b"license"})
    if embedded_cli:
        payload["eaclip-cli.exe"] = b"not a legacy-compatible package"
    info = dict(product="ClipHost Rust", version=VERSION + ".0", renderer="gpui", profile="release",
                architecture=arch, target=assets.TARGETS[arch], embeddedFrontend=False, files=records(payload))
    info_name = base + ".build-info.json"
    zip_name = base + ".zip"
    (directory / info_name).write_text(json.dumps(info), encoding="utf-8")
    with zipfile.ZipFile(directory / zip_name, "w") as archive:
        for name, data in payload.items():
            archive.writestr("ClipHost-Rust/" + name, data)
    sums = "".join(f"{sha((directory / name).read_bytes())}  {name}\n" for name in (zip_name, info_name))
    (directory / (base + ".SHA256SUMS.txt")).write_text(sums, encoding="utf-8")
    if installer:
        name = base + "-setup.exe"
        (directory / name).write_bytes(b"setup")
        (directory / (base + "-setup.sha256")).write_text(f"{sha(b'setup')}  {name}\n", encoding="ascii")


def cli(directory, arch="x64", *, root=True, extra=(), identity=None, alter=None, replace=None, skip=()):
    path = directory / (stem(arch) + "-cli.zip")
    files = {"eaclip-cli.exe": b"console " + arch.encode(), **runtime(arch)}
    info = dict(product="eaclip-cli", version=VERSION, architecture=arch, target=assets.TARGETS[arch],
                executable="eaclip-cli.exe", files=records(files))
    if identity:
        info.update(identity)
    if alter:
        alter(info["files"])
    files["build-info.json"] = json.dumps(info).encode()
    files.update(replace or {})
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        if root:
            archive.writestr("eaclip-cli/", b"")
        for name, data in files.items():
            if name not in skip:
                archive.writestr("eaclip-cli/" + name, data)
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", UserWarning)
            for name, data in extra:
                archive.writestr(name, data)
    path.with_suffix(".sha256").write_bytes(f"{sha(path.read_bytes())}  {path.name}\r\n".encode())
    return path


def metadata(manifest):
    tag = manifest["tag"]
    url = f"https://github.com/ceastld/eaclip/releases/download/{tag}/"
    return dict(tag_name=tag, draft=False, assets=[
        dict(name=f["name"], state="uploaded", size=f["sizeBytes"], digest="sha256:" + f["sha256"],
             browser_download_url=url + f["name"]) for f in manifest["files"]
    ])


class StandaloneCliAssets(unittest.TestCase):
    def setUp(self):
        scratch = Path(__file__).resolve().parents[2] / ".tmp"
        scratch.mkdir(exist_ok=True)
        temp = tempfile.TemporaryDirectory(dir=scratch)
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.assets = self.root / "assets"
        self.assets.mkdir()
        portable(self.assets, "x64")

    def validate(self, arches=("x64",), **options):
        return assets.validate_local_assets(VERSION, self.assets, arches, **options)

    def test_host_ocr_is_not_a_cli_dependency(self):
        portable(self.assets, "x64", ocr=True)
        cli(self.assets)
        self.assertEqual(len(self.validate(require_cli=True)["files"]), 5)
        for name in ("onnxruntime.dll", "onnxruntime_providers_shared.dll"):
            cli(self.assets, extra=[("eaclip-cli/" + name, b"unexpected")])
            with self.assertRaises(assets.AssetValidationError):
                self.validate(require_cli=True)

    def test_legacy_and_new_pairs_are_independent(self):
        for installer in (False, True):
            portable(self.assets, "x64", installer=installer)
            expected = 5 if installer else 3
            self.assertEqual(expected, len(self.validate()["files"]))
            with self.assertRaises(assets.AssetValidationError):
                self.validate(require_cli=True)
            path = cli(self.assets, root=installer)
            manifest = self.validate(require_installers=installer)
            self.assertEqual(expected + 2, len(manifest["files"]))
            self.assertEqual(manifest, self.validate(require_cli=True))
            self.assertEqual({p.name for p in self.assets.iterdir()}, {f["name"] for f in manifest["files"]})
            path.unlink()
            path.with_suffix(".sha256").unlink()

    def test_missing_half_or_unselected_architecture_rejected(self):
        path = cli(self.assets)
        path.unlink()
        with self.assertRaises(assets.AssetValidationError):
            self.validate()
        cli(self.assets).with_suffix(".sha256").unlink()
        with self.assertRaises(assets.AssetValidationError):
            self.validate()
        cli(self.assets)
        portable(self.assets, "arm64")
        with self.assertRaises(assets.AssetValidationError):
            self.validate(ARCHES)
        cli(self.assets, "arm64")
        with self.assertRaises(assets.AssetValidationError):
            self.validate()
        self.assertEqual(10, len(self.validate(ARCHES)["files"]))

    def test_cli_checksum_requires_exact_lowercase_digest_and_basename(self):
        path = cli(self.assets)
        value = sha(path.read_bytes())
        line = f"{value}  {path.name}"
        for invalid in (line.upper(), line.replace(value, value.upper()), line.replace(value, "0" * 64),
                        line.replace("  ", " "), line.replace(path.name, "../" + path.name), line + "\n\n",
                        line + "\n" + line, line + "\r", line + " ", " " * 600):
            with self.subTest(invalid=invalid[:75]), self.assertRaises(assets.AssetValidationError):
                path.with_suffix(".sha256").write_bytes(invalid.encode())
                self.validate()
        path.with_suffix(".sha256").write_bytes(line.encode("utf-8-sig"))
        with self.assertRaises(assets.AssetValidationError):
            self.validate()

    def test_cli_zip_identity_and_member_names(self):
        for change in (dict(product="ClipHost Rust"), dict(version=VERSION + ".0"), dict(architecture="arm64"),
                       dict(target=assets.TARGETS["arm64"]), dict(executable="cliphost-app.exe"), dict(files=None)):
            with self.subTest(change=change), self.assertRaises(assets.AssetValidationError):
                cli(self.assets, identity=change)
                self.validate()
        for name in ("eaclip-cli/", "eaclip-cli/eaclip-cli.exe", "eaclip-cli/EACLIP-CLI.EXE",
                     "eaclip-cli/extra.dll", "eaclip-cli/extra.pdb", "../x", r"eaclip-cli\other.dll",
                     "other/eaclip-cli.exe", "eaclip-cli/build-info.json"):
            with self.subTest(name=name), self.assertRaises(assets.AssetValidationError):
                cli(self.assets, extra=[(name, b"extra")])
                self.validate()

    def test_missing_members_and_links_with_matching_bytes_are_rejected(self):
        for name in ("eaclip-cli.exe", "build-info.json", "vcruntime140.dll", "msvcp140.dll"):
            with self.subTest(name=name), self.assertRaises(assets.AssetValidationError):
                cli(self.assets, skip=[name])
                self.validate()
        symlink = zipfile.ZipInfo("eaclip-cli/eaclip-cli.exe")
        symlink.create_system = 3
        symlink.external_attr = (stat.S_IFLNK | 0o777) << 16
        cli(self.assets, skip=["eaclip-cli.exe"], extra=[(symlink, b"console x64")])
        with self.assertRaises(assets.AssetValidationError):
            self.validate()

    def test_inner_digest_size_and_dll_identity_are_verified_even_with_valid_outer_digest(self):
        for alter in (lambda rows: rows.pop(), lambda rows: rows.append(rows[0]),
                      lambda rows: rows[1].update(name="eaclip-cli.exe"),
                      lambda rows: rows[0].update(sizeBytes=True), lambda rows: rows[0].update(sizeBytes=1),
                      lambda rows: rows[0].update(sha256="f"*64), lambda rows: rows[0].update(name="a.exe")):
            with self.assertRaises(assets.AssetValidationError):
                cli(self.assets, alter=alter)
                self.validate()
        with self.assertRaisesRegex(assets.AssetValidationError, "DLLs differ"):
            cli(self.assets, alter=lambda rows: rows[1].update(sizeBytes=5, sha256=sha(b"arm64")),
                replace={"vcruntime140.dll": b"arm64"})
            self.validate()
        for update in ({"msvcp140.dll": b"wrong runtime"}, {"eaclip-cli.exe": b"console x86"},
                       {"build-info.json": b"{invalid"}, {"build-info.json": b'{"files":[],"files":[]}'}):
            with self.assertRaises(assets.AssetValidationError):
                cli(self.assets, replace=update)
                self.validate()

    def test_size_limits_and_legacy_separation(self):
        cli(self.assets)
        for bound in ("MAX_CLI_ZIP", "MAX_CLI_INFO", "MAX_CLI_EXPANDED"):
            with patch.object(assets, bound, 10), self.assertRaises(assets.AssetValidationError):
                self.validate()
        portable(self.assets, "x64", embedded_cli=True)
        with self.assertRaisesRegex(assets.AssetValidationError, "outside the legacy"):
            self.validate()

    def test_local_cli_and_simulated_remote_receipts_cover_both_architectures(self):
        for arch in ARCHES:
            portable(self.assets, arch, installer=True)
            cli(self.assets, arch)
        output = self.root / "local"
        with redirect_stdout(io.StringIO()):
            self.assertEqual(0, assets.main(["local", "--version", VERSION, "--require-installers",
                                           "--require-cli", "--asset-directory", str(self.assets),
                                           "--output-directory", str(output)]))
        receipt = json.loads((output / "receipt.json").read_text())
        manifest = self.validate(ARCHES, require_cli=True, require_installers=True)
        self.assertEqual(manifest["files"], receipt["assets"])
        self.assertEqual(14, len(receipt["assets"]))

        def download(asset, destination):
            destination.write_bytes((self.assets / asset["name"]).read_bytes())

        upstream = metadata(manifest)
        with patch.object(assets, "_run_gh", return_value=json.dumps(upstream)), \
                patch.object(assets, "_download_public_asset", side_effect=download):
            result = assets.verify_remote_release(VERSION, self.assets, output_directory=self.root / "remote")
        self.assertEqual({"local-manifest.json", "release.json", "receipt.json"},
                         {p.name for p in (self.root / "remote").iterdir()})
        self.assertEqual({f["name"] for f in manifest["files"]}, {f["name"] for f in result["assets"]})
        row = next(a for a in upstream["assets"] if a["name"].endswith("arm64-cli.zip"))
        for changes in (dict(size=1), dict(state="pending"), dict(digest="sha256:"+"f"*64),
                        dict(browser_download_url=row["browser_download_url"].replace("arm64", "x64"))):
            with patch.dict(row, changes), self.assertRaises(assets.AssetValidationError):
                assets.validate_remote_release(upstream, manifest)

    def test_remote_requires_cli_before_reading_github_and_rejects_bad_download(self):
        with patch.object(assets, "_run_gh") as gh, redirect_stderr(io.StringIO()):
            self.assertEqual(1, assets.main(["remote", "--version", VERSION, "--architectures", "x64",
                                            "--require-cli", "--asset-directory", str(self.assets),
                                            "--output-directory", str(self.root / "absent")]))
            gh.assert_not_called()
        path = cli(self.assets)

        def download(asset, destination):
            body = (self.assets / asset["name"]).read_bytes()
            destination.write_bytes(b"!" + body[1:] if asset["name"] == path.name else body)

        with patch.object(assets, "_run_gh", return_value=json.dumps(metadata(self.validate()))), \
                patch.object(assets, "_download_public_asset", side_effect=download), \
                self.assertRaisesRegex(assets.AssetValidationError, "Downloaded SHA-256"):
            assets.verify_remote_release(VERSION, self.assets, architectures=["x64"], require_cli=True,
                                         output_directory=self.root / "tampered")
        self.assertEqual("failed", json.loads((self.root / "tampered/receipt.json").read_text())["status"])
        self.assertFalse(any(p.is_dir() for p in (self.root / "tampered").iterdir()))


if __name__ == "__main__":
    unittest.main()
