"""Mirror the verified Windows ZIPs from one eaclip release to CNB."""

import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import time
from urllib.error import HTTPError, URLError
from urllib.parse import quote, urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener

from rust_release_assets import _read_json, _regular, _sha256


CNB_REPO = "alinko-downloads/eaclip"
CNB_API = f"https://api.cnb.cool/{CNB_REPO}/-/releases"
CNB_SITE = f"https://cnb.cool/{CNB_REPO}/-/releases"
TAG = re.compile(r"rust-v[0-9]+\.[0-9]+\.[0-9]+")
SHA256 = re.compile(r"[0-9a-f]{64}")


class MirrorError(RuntimeError):
    pass


def https_url(url):
    parsed = urlsplit(url)
    if parsed.scheme != "https" or not parsed.hostname or parsed.port not in (None, 443) or parsed.username is not None:
        raise MirrorError("Expected a credential-free HTTPS URL")
    return parsed


class NoRedirects(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class HttpsRedirects(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        https_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


NO_REDIRECT = build_opener(NoRedirects())
PUBLIC = build_opener(HttpsRedirects())


@dataclass(frozen=True)
class Asset:
    path: Path
    name: str
    size: int
    sha256: str


def asset(path, name, digest):
    size = _regular(path).st_size
    if not size or not isinstance(digest, str) or not SHA256.fullmatch(digest) or _sha256(path) != digest:
        raise MirrorError(f"Frozen ZIP SHA-256 mismatch: {path.name}")
    return Asset(path, name, size, digest)


def collect_assets(root, tag, release, architectures):
    if release.get("tag_name") != tag or release.get("draft") is not False or release.get("prerelease") is not False:
        raise MirrorError("Expected a published GitHub Release for the selected tag")
    version = tag.removeprefix("rust-v")
    github_assets = release["assets"]
    for arch in architectures:
        name = f"eaclip-{version}-windows-{arch}.zip"
        portable = [item for item in github_assets if item.get("name") == name]
        if len(portable) != 1 or not (portable[0].get("digest") or "").startswith("sha256:"):
            raise MirrorError(f"Expected a published ZIP and digest for {name}")
        verified = asset(root / "assets" / name, name, portable[0]["digest"].removeprefix("sha256:"))
        if verified.size != portable[0].get("size"):
            raise MirrorError(f"Frozen ZIP size mismatch: {name}")
        yield verified

        directory = root / "dependencies" / f"rust-windows-dependency-{arch}"
        package = "cea.cliphost.rust" if arch == "x64" else "cea.cliphost.rust.arm64"
        filename = f"ClipHostRust.{version}.0.zip"
        receipt = _read_json(directory / "publication.json")
        records = [upload for dep in receipt["packages"] if dep.get("packageName") == package
                   for upload in dep["uploads"] if upload.get("remoteKey") == f"{package}/{filename}"]
        if receipt.get("version") != f"{version}.0" or len(records) != 1:
            raise MirrorError(f"Expected an exact frozen host dependency record for {arch}")
        name = filename if arch == "x64" else f"ClipHostRust-arm64.{version}.0.zip"
        yield asset(directory / package / filename, name, records[0]["sha256"])


def api_request(token, url, *, method="GET", body=None, allow_missing=False):
    parsed = https_url(url)
    if parsed.hostname != "api.cnb.cool" or not url.startswith(CNB_API):
        raise MirrorError("Unexpected CNB API or confirmation endpoint")
    headers = {"Authorization": f"Bearer {token}", "Accept": "application/json"}
    if body is not None:
        headers["Content-Type"] = "application/json"
    data = None if body is None else json.dumps(body, ensure_ascii=False).encode("utf-8")
    req = Request(url, data=data, method=method, headers=headers)
    try:
        with NO_REDIRECT.open(req, timeout=30) as reply:
            payload = reply.read()
            return json.loads(payload) if payload.strip() else {}
    except HTTPError as error:
        if allow_missing and error.code == 404:
            return None
        raise MirrorError(f"CNB API {method} returned HTTP {error.code}") from None
    except (URLError, TimeoutError):
        raise MirrorError(f"CNB API {method} could not be reached") from None


def get_release(token, tag, latest, title, body=None):
    lookup = f"{CNB_API}/tags/{tag}"
    mirror = api_request(token, lookup, allow_missing=True)
    if mirror is None:
        mirror = api_request(token, CNB_API, method="POST", body={
            "tag_name": tag,
            "target_commitish": "main",
            "name": title,
            "body": body if body is not None else f"Windows ZIP mirror. [Official Release](https://github.com/ceastld/eaclip/releases/tag/{tag})",
            "draft": False,
            "prerelease": False,
            "make_latest": "true" if tag == latest else "false",
        })
    if mirror.get("tag_name") != tag or not mirror.get("id") or mirror.get("draft") or mirror.get("prerelease"):
        raise MirrorError("Unexpected or unpublished CNB release")
    return mirror


def verify_public(url, expected):
    digest = hashlib.sha256()
    length = 0
    try:
        req = Request(url, headers={
            "User-Agent": "eaclip-cnb-mirror/1.0", "Accept-Encoding": "identity", "Cache-Control": "no-cache",
        })
        with PUBLIC.open(req, timeout=30) as reply:
            if reply.status != 200:
                raise MirrorError(f"Unexpected HTTP {reply.status} for {expected.name}")
            while block := reply.read(1024 * 1024):
                length += len(block)
                if length > expected.size:
                    raise MirrorError(f"CNB already serves different bytes for {expected.name}")
                digest.update(block)
    except HTTPError as error:
        if error.code == 404:
            return False
        raise MirrorError(f"Anonymous CNB download returned HTTP {error.code} for {expected.name}") from None
    except (URLError, TimeoutError):
        raise MirrorError(f"Anonymous CNB download failed for {expected.name}") from None
    if length != expected.size or digest.hexdigest() != expected.sha256:
        raise MirrorError(f"CNB already serves different bytes for {expected.name}")
    return True


def upload(token, release_id, expected):
    endpoint = f"{CNB_API}/{quote(release_id, safe='')}/asset-upload-url"
    slot = api_request(token, endpoint, method="POST", body={
        "asset_name": expected.name, "size": expected.size, "overwrite": False, "ttl": 0,
    })
    destination = slot["upload_url"]
    https_url(destination)
    try:
        with expected.path.open("rb") as stream:
            req = Request(destination, data=stream, method="PUT", headers={
                "Content-Type": "application/octet-stream", "Content-Length": str(expected.size),
            })
            with NO_REDIRECT.open(req, timeout=90):
                pass
    except HTTPError as error:
        raise MirrorError(f"CNB storage returned HTTP {error.code} for {expected.name}") from None
    except (URLError, TimeoutError):
        raise MirrorError(f"CNB storage upload failed for {expected.name}") from None
    confirmation = slot["verify_url"]
    if confirmation.startswith("/"):
        confirmation = "https://api.cnb.cool" + confirmation
    api_request(token, confirmation, method="POST")


def mirror_assets(assets, token, tag, latest, title, verify_only, *, release_body=None):
    release = None if verify_only else get_release(token, tag, latest, title, release_body)
    # A newly created release may report null until the first asset is registered.
    registered = release.get("assets") if release else None
    existing = {item["name"] for item in registered or []}
    for item in assets:
        url = f"{CNB_SITE}/download/{tag}/{item.name}"
        status = "verified" if verify_only else "reused"
        if not verify_public(url, item):
            if verify_only:
                raise MirrorError(f"CNB attachment is missing: {item.name}")
            if item.name not in existing:
                upload(token, release["id"], item)
                status = "uploaded"
            for delay in (2, 4, 8, 16):
                time.sleep(delay)
                if verify_public(url, item):
                    break
            else:
                raise MirrorError(f"CNB attachment is not yet publicly readable: {item.name}")
        print(f"{status}: {item.name} ({item.size} bytes), SHA-256 {item.sha256}", flush=True)
        yield {"name": item.name, "size": item.size, "sha256": item.sha256, "url": url, "status": status}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    parser.add_argument("tag")
    parser.add_argument("latest")
    parser.add_argument("--architectures", nargs="+", choices=("x64", "arm64"), required=True)
    parser.add_argument("--verify-only", action="store_true")
    args = parser.parse_args()
    if not TAG.fullmatch(args.tag) or not TAG.fullmatch(args.latest) or len(set(args.architectures)) != len(args.architectures):
        parser.error("Expected Rust release tags and distinct Windows architectures")
    token = os.environ.get("CNB_RELEASE_TOKEN")
    if not args.verify_only and not token:
        parser.error("Configure the CNB_RELEASE_TOKEN GitHub Actions secret with CNB Release read/write permission")
    try:
        release = _read_json(args.directory / "github.json")
        assets = list(collect_assets(args.directory, args.tag, release, args.architectures))
        report = list(mirror_assets(assets, token, args.tag, args.latest, release["name"], args.verify_only))
        (args.directory / "verified.json").write_text(json.dumps({"tag": args.tag, "assets": report}, indent=2) + "\n", encoding="utf-8")
    except (MirrorError, OSError, ValueError, KeyError, TypeError, RuntimeError) as error:
        # Avoid relaying exception values from signed upload or confirmation URLs.
        reason = str(error) if isinstance(error, MirrorError) else type(error).__name__
        print(f"CNB mirror failed: {reason}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
