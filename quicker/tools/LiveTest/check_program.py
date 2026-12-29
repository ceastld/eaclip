"""Validate the local V2 catalog and both native previews before executing any steps."""

import json
from pathlib import Path
import sys
from uuid import UUID

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "host/scripts"))
from rust_release_actions import _read_json, validate_clipboard_program


def check(root: Path):
    export = _read_json(root / "source.json")
    item = export["itemData"]
    live = _read_json(root / "catalog.json")
    one = _read_json(root / "v1.json")
    two = _read_json(root / "v2.json")
    if (not live["ok"] or live["storageIdentity"]["kind"] != "ACTION_STORAGE_KIND_CATALOG"
            or not (export["itemId"] == item["id"] == two["Id"] == str(UUID(export["itemId"])))
            or not (live["title"] == item["presentation"]["title"] == two["Presentation"]["Title"] == "剪贴板")
            or item["sharedActionInfo"]["sharedActionId"] != "9ec53d43-5539-4571-6886-08d8c752bfcb"
            or not (one["contextMenuData"] == two["Options"]["ContextMenuData"] == item["options"]["contextMenuData"])
            or live["operationType"] != "xAction" or one["actionType"] != 24):
        raise ValueError("剪贴板动作身份、类型或菜单不一致")
    expected = validate_clipboard_program(item["operationPayload"])
    for program in [json.loads(one["data"]), two["OperationPayload"], json.loads(live["data"])]:
        if validate_clipboard_program(program) != expected:
            raise ValueError("客户端或制品的安装版本与账号正文不同")
        if not any(v["Key"] == "rust_version" for v in program["Variables"]):
            raise ValueError("需要单变量版 rust_version")
    print(json.dumps(dict(revision=export["revision"], host=expected[0], launcher=expected[1])))


if __name__ == "__main__":
    check(Path(sys.argv[1]))
