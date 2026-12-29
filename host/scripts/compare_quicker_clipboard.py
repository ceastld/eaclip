"""Offline comparison of the clipboard entry and its two standalone variants."""

import argparse
import hashlib
import json
from pathlib import Path
import subprocess

from quicker_clipboard import BOOTSTRAP, candidate
from rust_release_actions import _read_bytes, _read_json, validate_clipboard_program


TOOLS = Path(__file__).resolve().parents[2] / "quicker" / "tools"


def compare(source: Path, out: Path, minimum: str | None, benchmark: bool):
    original = _read_json(source / "clipboard.json")
    core = _read_json(source / "core.json")
    out.mkdir(parents=True, exist_ok=False)
    results = {}
    baseline = None
    for name, action in (("baseline", original), ("current", candidate(original, core)),
                         ("stable", candidate(original, core, launcher=BOOTSTRAP))):
        folder = out / name
        if name == "baseline":
            files = [source / filename for filename in ("clipboard.json", "core.json", "cliphost.json")]
        else:
            draft = out / (name + ".json")
            draft.write_text(json.dumps(action, ensure_ascii=False, indent=2), encoding="utf-8")
            files = [draft]
        command = ["dotnet", "run", "--project", TOOLS / "MeasureAction", "-c", "Release"]
        if baseline:
            command.append("--no-build")
        subprocess.run([*command, "--", folder, *files, *(["--min-version", minimum] if minimum else [])], check=True)
        one, two = (_read_json(folder / f"v{i}.json") for i in (1, 2))
        v1, v2 = json.loads(one.pop("data")), two.pop("OperationPayload")
        sizes = [len(_read_bytes(folder / f"v{i}.json")) for i in (1, 2)]
        if baseline is None:
            baseline = one, two
            largest = max(sizes)
            if [len(p["SubPrograms"]) for p in (v1, v2)] != [2, 2]:
                raise ValueError("Expected the two original embedded subprograms")
            if benchmark:
                loader = next(p for p in v2["SubPrograms"] if p["Name"] == "CeaCore_Run")
                code = loader["Steps"][0]["IfSteps"][1]["InputParams"]["input"]["Value"]
                # Only execute the reviewed, package-local loader from revision 303.
                if hashlib.sha256(code.encode()).hexdigest() != "a1fbd93c605cc37e5b023c9a445a803f1153fb75b971f62ff45834f116556964":
                    raise ValueError("Review the changed baseline expression before benchmarking it")
        else:
            if (one, two) != baseline:
                raise ValueError("Action metadata or menu changed")
            expected = validate_clipboard_program(action["itemData"]["operationPayload"])
            for program in (v1, v2):
                if program["SubPrograms"] or validate_clipboard_program(program) != expected:
                    raise ValueError("Native preview changed the standalone program")
        results[name] = dict(v1=sizes[0], v2=sizes[1], maximum=max(sizes),
                             savedPercent=round((1 - max(sizes) / largest) * 100, 2))

    summary = json.dumps(results, indent=2)
    print(summary, flush=True)
    (out / "sizes.json").write_text(summary, encoding="utf-8")
    if benchmark:
        subprocess.run(["dotnet", "run", "--project", TOOLS / "ProbeAction", "-c", "Release",
                        "--", *(out / name / "v2.json" for name in results)], check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="Folder with clipboard.json, core.json and cliphost.json exports")
    parser.add_argument("output", type=Path, help="New local output directory")
    parser.add_argument("--min-version", help="Override MinQuickerVersion for all previews")
    parser.add_argument("--benchmark", action="store_true", help="Run loader expressions against a test launcher")
    args = parser.parse_args()
    compare(args.source, args.output, args.min_version, args.benchmark)
