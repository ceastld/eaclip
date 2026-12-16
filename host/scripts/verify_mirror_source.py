"""Check the frozen x64 assets before a software-only mirror or a later retry."""
import json
from pathlib import Path
import sys

from rust_release_assets import validate_local_assets, validate_remote_release


def verify(release, directory, tag):
    if release.get("prerelease") is not False or release.get("tag_name") != tag:
        raise ValueError("Expected the published stable release for this tag")
    manifest = validate_local_assets(tag.removeprefix("rust-v"), directory, ("x64",),
                                     require_installers=True)
    # publish already downloaded and verified every file. Check its current GitHub
    # digest again so a retry cannot mirror a changed or incomplete release.
    return validate_remote_release(release, manifest)


if __name__ == "__main__":
    metadata, assets, tag = sys.argv[1:]
    verified = verify(json.loads(Path(metadata).read_text(encoding="utf-8-sig")), assets, tag)
    print(f"Verified {len(verified)} frozen attachments against {tag}")
