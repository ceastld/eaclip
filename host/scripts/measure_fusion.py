"""仅在 Windows CI 上测量链接体积，校验入口时不启动托盘、截图、监听和登录。"""
import io
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
from zipfile import ZIP_DEFLATED, ZipFile


def measure(exe):
    data = exe.read_bytes()
    pe = struct.unpack_from("<I", data, 60)[0]
    if data[pe:pe+6] != b"PE\0\0d\x86":
        raise ValueError("仅支持 Windows x64 PE")
    count = struct.unpack_from("<H", data, pe+6)[0]
    first = pe + 24 + struct.unpack_from("<H", data, pe+20)[0]
    sections = {}
    for i in range(count):
        name, size = struct.unpack_from("<8s8xI", data, first + 40*i)
        sections[name.rstrip(b"\0").decode()] = size
    buf = io.BytesIO()
    with ZipFile(buf, "w", ZIP_DEFLATED, compresslevel=6) as z:
        z.writestr("cliphost-app.exe", data)
    return {"exe": len(data), "zip": buf.tell(), **sections}


def probe(exe, arg):
    result = subprocess.run([exe, arg], capture_output=True, timeout=30, check=True)
    return result.stdout.decode("utf-8").strip()


def check_roles(exe):
    with tempfile.TemporaryDirectory(dir=exe.parent) as d:
        for name in ("cliphost-app", "eaclip-cli", "raishot", "raishot-gpui", "raishot-cli"):
            alias = Path(d) / (name + ".exe")
            os.link(exe, alias)
            if probe(alias, "--fusion-role") != alias.name:
                raise ValueError(f"入口分派不一致 {name}")
            if name == "cliphost-app" and "EaClip" not in probe(alias, "--help"):
                raise ValueError("Clip 启动入口错误")
            if name == "eaclip-cli" and "eaclip-cli" not in probe(alias, "--version"):
                raise ValueError("Clip CLI 入口错误")
            if name in ("raishot-cli", "raishot-gpui"):
                cap = json.loads(probe(alias, "--capture-result-capabilities"))
                if cap["protocol"] != "raishot.capture-result-json" or not cap["in_process"]:
                    raise ValueError(f"截图能力回执错误 {name}")
            if name == "raishot-cli":
                cap = json.loads(probe(alias, "--capture-copy-capabilities"))
                if cap["protocol"] != "raishot.capture-copy-json" or not cap["in_process"]:
                    raise ValueError("单次复制能力回执错误")
            print("ROLE_OK", name)


if __name__ == "__main__":
    path = Path(sys.argv[1]).resolve(strict=True)
    sizes = measure(path)
    print("FUSION_BYTES", json.dumps(sizes), flush=True)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as summary:
            print("| 文件或节 | 字节 | MiB |\n|---|---:|---:|", file=summary)
            for key, value in sizes.items():
                print(f"| {key} | {value} | {value/1048576:.3f} |", file=summary)
    if sys.argv[2] == "combined":
        check_roles(path)
