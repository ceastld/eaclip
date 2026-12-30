"""Wait for the public changelog and both download surfaces to match GitHub Latest."""
import json
import os
import re
import time
from html.parser import HTMLParser
from http.client import HTTPException
from urllib.error import HTTPError
from urllib.request import Request, urlopen

from notify_update_api import REPO, VERSION

SITE = "https://clip.alinko.cc"
RELEASES = f"https://github.com/{REPO}/releases"
LATEST = f"https://api.github.com/repos/{REPO}/releases/latest"
PACKAGES = {"installer": "-setup.exe", "portable": ".zip"}


def read(url):
    request = Request(url, headers={"User-Agent": "eaclip-site-check", "Cache-Control": "no-cache"})
    if url == LATEST and os.environ.get("GH_TOKEN"):
        request.add_unredirected_header("Authorization", "Bearer " + os.environ["GH_TOKEN"])
    with urlopen(request, timeout=12) as response:
        data = response.read(1_048_577)
    if len(data) > 1_048_576:
        raise ValueError("Oversized response")
    return data.decode("utf-8")


class Links(HTMLParser):
    def __init__(self, html):
        super().__init__()
        self.hrefs = []
        self.feed(html)
        self.close()

    def handle_starttag(self, tag, attrs):
        if tag == "a" and (href := dict(attrs).get("href")):
            self.hrefs.append(href)

    def first_version(self, path, suffix=""):
        prefix = f"{RELEASES}/{path}/rust-v"
        href = next((h for h in self.hrefs if h.startswith(prefix) and h.endswith(suffix)), "")
        pattern = rf"({VERSION})" + (r"/eaclip-\1" + re.escape(suffix) if suffix else "")
        match = re.fullmatch(pattern, href.removeprefix(prefix))
        return match[1] if match else "missing/invalid"


def published(version):
    release = json.loads(read(LATEST))
    tag = "rust-v" + version
    if (release["tag_name"] != tag or release["draft"] or release["prerelease"]
            or release["html_url"] != f"{RELEASES}/tag/{tag}"):
        return False
    stem = f"{RELEASES}/download/{tag}/eaclip-{version}-windows-x64"
    available = {a["browser_download_url"] for a in release["assets"]
                 if a["state"] == "uploaded" and a["size"] > 0}
    return all(stem + suffix in available for suffix in PACKAGES.values())


def check(target):
    versions = {"/docs/changelog/": Links(read(SITE + "/docs/changelog/")).first_version("tag")}
    for path in ("/", "/download/"):
        links = Links(read(SITE + path))
        for name, suffix in PACKAGES.items():
            versions[f"{path} {name}"] = links.first_version("download", "-windows-x64" + suffix)
    summary = ", ".join(f"{key}={value}" for key, value in versions.items())
    version = versions["/docs/changelog/"]
    if len(set(versions.values())) != 1 or not re.fullmatch(VERSION, version):
        return False, summary
    if tuple(map(int, version.split("."))) < tuple(map(int, target.split("."))):
        return False, summary
    if not published(version):
        return False, summary + ", GitHub Latest or its x64 assets do not match"
    return True, summary


def main():
    tag = os.environ.get("RELEASE_TAG", "")
    if not re.fullmatch("rust-v" + VERSION, tag):
        raise ValueError("Expected RELEASE_TAG=rust-vX.Y.Z")
    deadline = time.monotonic() + 300
    while True:
        try:
            ok, summary = check(tag.removeprefix("rust-v"))
            if ok:
                print(f"Verified {SITE} against GitHub Latest ({summary})")
                return
        except HTTPError as error:
            summary = f"HTTP {error.code}"
        except (OSError, HTTPException, ValueError, KeyError, TypeError) as error:
            summary = type(error).__name__
        if time.monotonic() + 15 >= deadline:
            raise RuntimeError(f"Website did not confirm {tag} or newer ({summary}). "
                               "Check the website deployment and retry only the website job.")
        print(f"Waiting for the website to confirm {tag} or newer ({summary})", flush=True)
        time.sleep(15)


if __name__ == "__main__":
    main()
