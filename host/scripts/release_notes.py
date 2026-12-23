"""Build the GitHub download table from the verified release manifest."""
import argparse
from datetime import date, datetime, timedelta, timezone
import json
from pathlib import Path
import re

from rust_release_assets import REPOSITORY


def render(manifest, notes, published):
    version = manifest["version"]
    tag = manifest["tag"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) or tag != f"rust-v{version}":
        raise ValueError("Release tag and version must match")
    heading, _, changes = notes.strip().partition("\n")
    if (not heading.startswith("#") or not changes.strip()
            or not re.search(rf"(?<![0-9.]){re.escape(version)}(?![0-9.])", heading)):
        raise ValueError("Expected the release version in the heading and nonempty changes")

    labels = {"x64": "Windows x64", "arm64": "Windows ARM64"}
    columns = [arch for arch in labels if arch in manifest["architectures"]]
    if not columns or len(columns) != len(manifest["architectures"]):
        raise ValueError("Expected x64 and/or arm64 once each")
    names = {item["name"] for item in manifest["files"]}
    base = f"https://github.com/{REPOSITORY}/releases/download/{tag}"
    # GitHub renders the table. GPUI ignores this one uninterrupted HTML block
    # and starts its in-app notes at the first Markdown change heading.
    headers = "".join(f"<th>{labels[arch]}</th>" for arch in columns)
    lines = ["<table>", f"<thead><tr><th>下载</th>{headers}</tr></thead>", "<tbody>"]
    for label, suffix in (("安装版", "-setup.exe"), ("便携版", ".zip")):
        cells = []
        for arch in columns:
            name = f"eaclip-{version}-windows-{arch}{suffix}"
            if name not in names:
                raise ValueError(f"Missing download: {name}")
            cells.append(f'<td><a href="{base}/{name}">{name}</a></td>')
        lines.append(f"<tr><td>{label}</td>{''.join(cells)}</tr>")
    lines.extend(["</tbody>", "</table>", f"<p>({published.isoformat()})</p>"])
    return "\n".join(lines) + "\n\n" + changes.strip() + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("manifest", type=Path)
    parser.add_argument("notes", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--date", type=date.fromisoformat,
                        default=datetime.now(timezone(timedelta(hours=8))).date())
    args = parser.parse_args()
    body = render(json.loads(args.manifest.read_text(encoding="utf-8")),
                  args.notes.read_text(encoding="utf-8-sig"), args.date)
    args.output.write_text(body, encoding="utf-8", newline="\n")
