"""Notify app-updates once and verify that installed clients can see this release."""
import json
import os
import re
import time
from http.client import HTTPException
from urllib.error import HTTPError
from urllib.request import Request, urlopen

REPO = "ceastld/eaclip"
API = "https://update.alinko.cc/eaclip/version.json"
DISPATCH = "https://api.github.com/repos/ceastld/app-updates/dispatches"
VERSION = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
HEADERS = {"User-Agent": "eaclip-release-notification", "Accept": "application/vnd.github+json"}


def github(request):
    for attempt in range(3):
        try:
            with urlopen(request, timeout=20) as response:
                if request.get_method() == "GET":
                    return json.load(response)
                if response.status != 204:
                    raise ValueError("Release notification was not accepted")
                return
        except HTTPError as error:
            if attempt == 2:
                raise
            if error.code == 429 or (error.code == 403 and (
                    error.headers.get("Retry-After") or error.headers.get("X-RateLimit-Remaining") == "0"
                    or "rate limit" in str(error.reason).lower())):
                reset = int(error.headers.get("X-RateLimit-Reset", "0")) - int(time.time()) + 1
                delay = int(error.headers.get("Retry-After", "0")) or (reset if reset > 0 else 60 * 2 ** attempt)
                if delay > 120:
                    raise
            elif request.get_method() == "GET" and error.code in (404, 500, 502, 503, 504):
                delay = 3 * 2 ** attempt
            else:
                raise
        except (OSError, HTTPException):
            if request.get_method() != "GET" or attempt == 2:
                raise
            delay = 3 * 2 ** attempt
        print(f"Retrying GitHub {request.get_method()} in {delay}s", flush=True)
        time.sleep(delay)


def verified_archive(release, tag, *, skip_arm_only=False):
    if (release["draft"] or release["prerelease"] or release["tag_name"] != tag
            or release["html_url"] != f"https://github.com/{REPO}/releases/tag/{tag}"):
        raise ValueError("Expected a public stable eaclip Release")
    prefix = f'eaclip-{tag.removeprefix("rust-v")}-windows-'
    # A published event or a manual retry can bypass the release workflow's matrix guard.
    # Only skip a complete ARM64 release. Partial x64 attachments must still fail validation.
    arm_only = skip_arm_only and bool(release["assets"]) and all(
        a["name"].startswith(prefix + "arm64") for a in release["assets"])
    stem = prefix + ("arm64" if arm_only else "x64")
    assets = {}
    for suffix in (".zip", ".build-info.json", ".SHA256SUMS.txt"):
        matches = [a for a in release["assets"] if a["name"] == stem + suffix]
        if len(matches) != 1 or matches[0]["state"] != "uploaded" or matches[0]["size"] <= 0:
            raise ValueError(f"Missing or incomplete release asset: {stem}{suffix}")
        assets[suffix] = matches[0]
    archive = assets[".zip"]
    if not re.fullmatch(r"sha256:[a-fA-F0-9]{64}", archive.get("digest") or ""):
        raise ValueError("Missing GitHub ZIP digest")
    return None if arm_only else archive


def read_archive(tag, *, skip_arm_only=False):
    release = github(Request(
        f"https://api.github.com/repos/{REPO}/releases/tags/{tag}",
        headers={**HEADERS, "Authorization": "Bearer " + os.environ["GH_TOKEN"]},
    ))
    return verified_archive(release, tag, skip_arm_only=skip_arm_only)


def matches(manifest, version, archive, *, require_mirror=False):
    if (manifest.get("product") != "eaclip" or manifest.get("release") != version
            or manifest.get("version") != version + ".0"):
        return False
    tag = "rust-v" + version
    bases = [f"https://quicker-pkgs.s3.bitiful.net/eaclip/{tag}"]
    if not require_mirror:
        bases.append(f"https://github.com/{REPO}/releases/download/{tag}")
    stem = archive["name"].removesuffix(".zip")
    return (manifest.get("sha256") == archive["digest"][7:].lower()
            and manifest.get("size") == archive["size"]
            and any(manifest.get("downloadUrl") == f"{base}/{stem}.zip"
                    and manifest.get("sha256SumsUrl") == f"{base}/{stem}.SHA256SUMS.txt"
                    for base in bases))


def read_manifest():
    request = Request(API, headers={"User-Agent": HEADERS["User-Agent"], "Cache-Control": "no-cache"})
    with urlopen(request, timeout=12) as response:
        data = response.read(65537)
    if len(data) > 65536:
        raise ValueError("Update manifest exceeds the client size limit")
    manifest = json.loads(data)
    if not isinstance(manifest, dict):
        raise ValueError("Expected an update manifest")
    return manifest


def deployed(manifest, version, archive, *, require_mirror=False):
    actual = manifest.get("release")
    if (manifest.get("product") == "eaclip" and isinstance(actual, str)
            and re.fullmatch(VERSION, actual)
            and tuple(map(int, actual.split("."))) > tuple(map(int, version.split(".")))):
        # A delayed mirror must never switch a newer release back to this tag.
        return matches(manifest, actual, read_archive("rust-v" + actual))
    return matches(manifest, version, archive, require_mirror=require_mirror)


def wait_for_api(version, archive, *, require_mirror=False):
    # Only the publisher polls, with a bounded wait and no credentials.
    deadline = time.monotonic() + 300
    while True:
        try:
            manifest = read_manifest()
            if deployed(manifest, version, archive, require_mirror=require_mirror):
                print(f'Verified deployed API: {manifest["version"]}')
                return
            message = f'last reported release: {manifest.get("release")}, mirror required: {require_mirror}'
        except (OSError, HTTPException, ValueError) as error:
            message = str(error)
        if time.monotonic() + 10 >= deadline:
            raise RuntimeError(f"Update API did not confirm {version} ({message}). Check app-updates and rerun notification only.")
        time.sleep(10)


def main():
    tag = os.environ["RELEASE_TAG"]
    if not re.fullmatch("rust-v" + VERSION, tag):
        raise ValueError("Expected a stable Rust release tag")
    archive = read_archive(tag, skip_arm_only=True)
    if archive is None:
        print("ARM64-only release verified. No x64 update notification is needed.")
        return
    if not os.environ.get("DISPATCH_TOKEN"):
        raise ValueError("Configure APP_UPDATES_DISPATCH_TOKEN for ceastld/app-updates")
    version = tag.removeprefix("rust-v")
    prefer_mirror = os.environ.get("PREFER_MIRROR") == "true"
    if prefer_mirror and deployed(read_manifest(), version, archive, require_mirror=True):
        print("The update API already serves the verified mirror or a newer release.")
        return
    payload = {"event_type": "release-published",
               "client_payload": {"product": "eaclip", "repository": REPO, "tag": tag}}
    try:
        github(Request(DISPATCH, data=json.dumps(payload).encode(), headers={
            **HEADERS, "Authorization": "Bearer " + os.environ["DISPATCH_TOKEN"],
            "Content-Type": "application/json", "X-GitHub-Api-Version": "2022-11-28",
        }))
    except HTTPError as error:
        if error.code < 500:
            raise
        print(f"Dispatch returned {error.code}. Checking the public manifest before any manual retry.")
    except (OSError, HTTPException):
        print("Dispatch result unknown. Checking the public manifest without resending.")
    wait_for_api(version, archive, require_mirror=prefer_mirror)


if __name__ == "__main__":
    main()
