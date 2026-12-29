"""Build the standalone Rust clipboard action from a Quicker V2 catalog export.

Only the clipboard entry changes. Other actions still own their references to
CeaCore_Run and ClipHost. No network, synchronization or publication here.
"""

from __future__ import annotations

import argparse
from copy import deepcopy
import json
from pathlib import Path
import re


PACKAGE = '$=Environment.Version.Major >= 10 ? "cea.clip.quicker.rust.net10" : "cea.clip.quicker.rust"'
BOOTSTRAP = "0.34.11.0"

# The stable adapter owns the compiled entry. Pass the current host floor each
# time, including on cache hits after an action update in a running client.
HOT = """$=var e=AppDomain.CurrentDomain.GetData("EaClip.Clipboard.v1") as Tuple<Version,Action<object,string>>;
if(e==null || e.Item1<Version.Parse("@launcher")) return true;
e.Item2.Invoke(_context,{rust_version});
return false;"""

COLD = """$=var file=Directory.GetFiles(Path.GetFullPath({packagePath}),"IntelliTools.Quicker.*.dll").Single();
var id=System.Reflection.AssemblyName.GetAssemblyName(file);
if(id.Name!="IntelliTools.Quicker."+id.Version || id.Name+".dll"!=Path.GetFileName(file) || id.Version<Version.Parse("@launcher"))
    throw new InvalidOperationException("Invalid EaClip adapter");
System.Reflection.Assembly.LoadFrom(file).GetType("IntelliTools.Quicker.Bootstrap",true).GetMethod("Run").Invoke(null,new object[]{_context,{rust_version},"@launcher"});
return file;"""

# Keep the method unbound. In particular never retain the first invocation's
# context, target window, command or host version in the Quicker process.
COMPAT_HOT = """$=var run=AppDomain.CurrentDomain.GetData("EaClip.Run.@launcher") as Action<IActionContext,string,bool,bool,string>;
if(run==null) return true;
run.Invoke(_context,"clip toggle",true,false,{rust_version});
return false;"""

# dependencycheck returns the highest compatible package, possibly newer than
# the minimum. Check both identities before executing either assembly.
COMPAT_COLD = """$=var dir=Path.GetFullPath({packagePath});
Version best=null;
foreach(var file in Directory.GetFiles(dir,"IntelliTools.*.dll")){
    Version v;
    if(Version.TryParse(Path.GetFileNameWithoutExtension(file).Substring("IntelliTools.".Length),out v)
        && v>=Version.Parse("@launcher") && (best==null || v>best)) best=v;
}
if(best==null) throw new InvalidOperationException("EaClip requires @launcher");
var main=Path.Combine(dir,"IntelliTools."+best+".dll");
var adapter=Path.Combine(dir,"IntelliTools.Quicker."+best+".dll");
foreach(var path in new string[]{main,adapter}){
    var id=System.Reflection.AssemblyName.GetAssemblyName(path);
    if(id.Name!=Path.GetFileNameWithoutExtension(path) || id.Version!=best)
        throw new InvalidOperationException("Invalid EaClip DLL: "+path);
}
System.Reflection.Assembly.LoadFrom(adapter);
var dll=System.Reflection.Assembly.LoadFrom(main);
System.Runtime.CompilerServices.RuntimeHelpers.RunModuleConstructor(dll.ManifestModule.ModuleHandle);
var method=dll.GetType("IntelliTools.Launcher",true).GetMethod("RunRustWithInstallFromAction");
var run=(Action<IActionContext,string,bool,bool,string>)method.CreateDelegate(typeof(Action<IActionContext,string,bool,bool,string>));
run.Invoke(_context,"clip toggle",true,false,{rust_version});
AppDomain.CurrentDomain.SetData("EaClip.Run.@launcher",run);
return dir;"""


def version(value: str) -> str:
    if not isinstance(value, str) or not re.fullmatch(r"[0-9]+(?:\.[0-9]+){3}", value):
        raise ValueError(f"Expected a four-part version, got {value!r}")
    if any(int(n) > 65535 or str(int(n)) != n for n in value.split(".")):
        raise ValueError(f"Invalid assembly version {value!r}")
    return value


def parts(value: str) -> tuple[int, ...]:
    return tuple(map(int, version(value).split(".")))


def read_versions(steps: list[dict], variable_host: str | None = None) -> tuple[str, str]:
    """Extract candidate floors only. Callers must also check the entire template."""
    try:
        gate, = steps
        inputs = gate.get("inputParams", gate.get("InputParams"))
        cell = inputs["condition"]
        text = cell.get("value", cell.get("Value"))
        values = re.findall(r'"(?:EaClip\.Run\.)?([0-9]+(?:\.[0-9]+){3})"', text)
        if variable_host is None:
            launcher, host = values
        else:
            launcher, = values
            host = variable_host
    except (AttributeError, KeyError, TypeError, ValueError) as exc:
        raise ValueError("Unrecognized clipboard entry") from exc
    return version(host), version(launcher)


def clipboard_steps(host: str | None, launcher: str) -> list[dict]:
    """New actions read the variable. A literal host reproduces revision 304 for verification."""
    def expression(template):
        code = template.replace("@launcher", version(launcher))
        return code if host is None else code.replace("{rust_version}", f'"{version(host)}"')

    def step(key, outputs, **inputs):
        return dict(stepRunnerKey="sys:" + key, outputParams=outputs,
                    inputParams={name: {"value": value} for name, value in inputs.items()})

    hot, cold = (HOT, COLD) if parts(launcher) >= parts(BOOTSTRAP) else (COMPAT_HOT, COMPAT_COLD)
    gate = step("if", {}, condition=expression(hot))
    gate["ifSteps"] = [
        step("dependencycheck", {"packagePath": "packagePath"}, packageName=PACKAGE,
             packageVersion=launcher.rsplit(".", 1)[0], stopIfFail="1"),
        step("assign", {"output": "packagePath"}, input=expression(cold), stopIfFail="1"),
    ]
    # Quicker 1.45's debug logger reads the selected branch's Count before
    # checking for null. The cache hit has no work left but must have a list.
    gate["elseSteps"] = []
    return [gate]


def migration_versions(program: dict, core: dict) -> tuple[str, str]:
    sub = core["itemData"]
    if core["itemType"] != "subprogram" or core["itemId"] != sub["id"] or sub["name"] != "CeaCore_Run":
        raise ValueError("Expected CeaCore_Run")
    entry, = program["steps"]
    expected = {"subProgram": "%%" + sub["id"], "var:cmd": "clip toggle",
                "var:handleActionParam": "true", "var:host_backend": "rust", "stopIfFail": "1"}
    inputs = entry["inputParams"]
    if (program["variables"] or entry["stepRunnerKey"] != "sys:subprogram" or entry.get("disabled") or entry.get("delayMs")
            or entry.get("ifSteps") or entry.get("elseSteps") or entry["outputParams"]
            or inputs.keys() - expected.keys() - {"summary", "skipDebugOutput"}
            or any(inputs[k].get("value") != v or inputs[k].get("varKey") for k, v in expected.items())):
        raise ValueError("Unexpected clipboard entry. Review new behavior before replacing it.")
    versions = {var["key"]: var.get("defaultValue") for var in sub["variables"] if var["type"] == 0}
    return versions["rust_version"], versions["rust_launcher_version"]


def candidate(source: dict, core: dict | None, launcher: str | None = None, host: str | None = None) -> dict:
    result = deepcopy(source)
    item = result["itemData"]
    program = item["operationPayload"]
    if (result["itemType"] != "action" or result["itemId"] != item["id"] or item.get("useSource")
            or item["presentation"]["title"] != "剪贴板" or item["operationType"] != "xAction"
            or program["subPrograms"] or not program["limitSingleInstance"]):
        raise ValueError("Expected the editable clipboard action")
    if core is not None:
        old_host, floor = migration_versions(program, core)
        program["variables"] = [{"key": "packagePath", "type": 0}]
    else:
        # A catalog round trip can materialize default fields. Validate them
        # using the same checks as the native release preview.
        gate, = program["steps"]
        if gate.get("elseSteps") is None:
            gate["elseSteps"] = []
        if __package__:
            from .rust_release_actions import validate_clipboard_program
        else:
            from rust_release_actions import validate_clipboard_program
        old_host, floor = validate_clipboard_program(program)
    if parts(host or old_host) < parts(old_host) or parts(launcher or floor) < parts(floor):
        raise ValueError("Version downgrade")
    variable = next((v for v in program["variables"] if v["key"] == "rust_version"), None)
    if variable is None:
        variable = dict(key="rust_version", type=0, saveState=False, isInput=False, isOutput=False)
        program["variables"].insert(0, variable)
        program["steps"] = clipboard_steps(None, launcher or floor)
    elif launcher and launcher != floor:
        program["steps"] = clipboard_steps(None, launcher)
    # On subsequent desktop upgrades, this is the only field that changes.
    variable["defaultValue"] = host or old_host
    return result


if __name__ == "__main__":
    from rust_release_actions import _read_json

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--core", type=Path, help="CeaCore_Run export for the initial migration only")
    parser.add_argument("--launcher", help="Explicitly raise the launcher floor")
    parser.add_argument("--host", help="Change the minimum desktop version without changing the launcher")
    args = parser.parse_args()
    draft = candidate(_read_json(args.source), _read_json(args.core) if args.core else None, args.launcher, args.host)
    with args.output.open("x", encoding="utf-8") as stream:
        json.dump(draft, stream, ensure_ascii=False, indent=2)
