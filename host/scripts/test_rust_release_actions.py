"""Offline release evidence for both generations of the Quicker clipboard."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest

if __package__:
    from .quicker_clipboard import BOOTSTRAP, candidate, clipboard_steps
    from .rust_release_actions import ActionEvidenceError, verify_action_evidence
else:
    from quicker_clipboard import BOOTSTRAP, candidate, clipboard_steps
    from rust_release_actions import ActionEvidenceError, verify_action_evidence


HOST = "0.34.9.0"
LAUNCHER = "0.32.28.0"
ACTION = dict(key="eaclip/clipboard", title="剪贴板", command="clip toggle",
              actionId="11111111-1111-4111-8111-111111111111",
              sharedActionId="22222222-2222-4222-8222-222222222222",
              minimumLauncherVersion=LAUNCHER)


def standalone(launcher=LAUNCHER):
    return dict(limitSingleInstance=True, subPrograms=[], variables=[dict(key="packagePath", type=0)],
                steps=clipboard_steps(HOST, launcher))


def native_step(step):
    return dict(StepRunnerKey=step["stepRunnerKey"], Disabled=False, Collapsed=False, DelayMs=0, Note=None,
                InputParams={k: dict(Value=v["value"], VarKey=None) for k, v in step["inputParams"].items()},
                OutputParams=step["outputParams"], ElseSteps=step.get("elseSteps"),
                IfSteps=[native_step(s) for s in step["ifSteps"]] if "ifSteps" in step else None)


def embedded():
    def runtime(identifier, name):
        return dict(id=identifier, name=name, steps=[], subPrograms=[], variables=[
            dict(key="rust_version", type=0, defaultValue=HOST),
            dict(key="rust_launcher_version", type=0, defaultValue=LAUNCHER)])

    def call(**inputs):
        return dict(stepRunnerKey="sys:subprogram", inputParams={k: {"value": v} for k, v in inputs.items()})

    core = runtime("33333333-3333-4333-8333-333333333333", "CeaCore_Run")
    host = runtime("44444444-4444-4444-8444-444444444444", "ClipHost")
    core["variables"].append(dict(key="handleActionParam", type=2, defaultValue=True))
    core["steps"] = [call(subProgram="%%" + host["id"])]
    root = call(subProgram="CeaCore_Run", **{"var:cmd": "clip toggle", "var:host_backend": "rust",
                                           "var:handleActionParam": "true"})
    return dict(steps=[root], subPrograms=[core, host], variables=[])


class ClipboardMigrationTests(unittest.TestCase):
    def setUp(self):
        program = embedded()
        core, _ = program.pop("subPrograms")
        self.core = dict(itemType="subprogram", itemId=core["id"], itemData=core)
        step, = program["steps"]
        step["inputParams"]["subProgram"]["value"] = "%%" + core["id"]
        step["inputParams"]["stopIfFail"] = {"value": "1"}
        step["outputParams"] = {}
        program.update(payloadType="xAction", limitSingleInstance=True, subPrograms=[])
        self.source = dict(itemType="action", itemId=ACTION["actionId"], revision=7, itemData=dict(
            id=ACTION["actionId"], presentation=dict(title=ACTION["title"]), operationType="xAction",
            operationPayload=program, options=dict(contextMenuData="设置|setting clip"),
            sharedActionInfo=dict(sharedActionId=ACTION["sharedActionId"])))

    def test_host_update_preserves_launcher_and_menu_after_roundtrip(self):
        for launcher in (None, BOOTSTRAP):
            draft = candidate(self.source, self.core, launcher)
            program = draft["itemData"]["operationPayload"]
            self.assertEqual(clipboard_steps(None, launcher or LAUNCHER), program["steps"])
            program["variables"][0].update(saveState=False, isInput=False)
            program["steps"][0].update(disabled=False, delayMs=0)
            next_host = "0.35.0.0"
            updated = candidate(draft, None, host=next_host)
            # Both calls bind the same variable, so only its default changes.
            original = json.dumps(draft)
            self.assertEqual(1, original.count(HOST))
            self.assertEqual(2, original.count("{rust_version}"))
            self.assertEqual(program["steps"], updated["itemData"]["operationPayload"]["steps"])
            self.assertEqual(original.replace(HOST, next_host), json.dumps(updated))
            self.assertEqual(draft, candidate(draft, None))
            self.assertEqual(draft["itemData"]["options"], self.source["itemData"]["options"])
            self.assertEqual("sys:subprogram", self.source["itemData"]["operationPayload"]["steps"][0]["stepRunnerKey"])
            with self.assertRaises(ValueError):
                candidate(updated, None, host=HOST)

    def test_refuse_changed_command_and_downgrade(self):
        draft = candidate(self.source, self.core, BOOTSTRAP)
        with self.assertRaises(ValueError):
            candidate(draft, None, launcher=LAUNCHER)
        gate, = draft["itemData"]["operationPayload"]["steps"]
        gate["ifSteps"][0]["inputParams"]["packageName"]["value"] = "another.package"
        with self.assertRaises(ValueError):
            candidate(draft, None, host="0.35.0.0")
        self.source["itemData"]["operationPayload"]["steps"][0]["inputParams"]["var:cmd"]["value"] = "clip hide"
        with self.assertRaises(ValueError):
            candidate(self.source, self.core)

    def test_migrate_literal_host_when_new_host_equals_launcher(self):
        self.source["itemData"]["operationPayload"] = standalone(BOOTSTRAP)
        draft = candidate(self.source, None, host=BOOTSTRAP)
        program = draft["itemData"]["operationPayload"]
        var, path = program["variables"]
        self.assertEqual(("rust_version", 0, False, BOOTSTRAP),
                         (var["key"], var["type"], var["saveState"], var["defaultValue"]))
        self.assertEqual("packagePath", path["key"])
        next_host = "0.34.12.0"
        updated = candidate(draft, None, host=next_host)
        var["defaultValue"] = next_host
        self.assertEqual(draft, updated)

    def test_empty_cache_hit_branch_survives_v1_debugging(self):
        draft = candidate(self.source, self.core, BOOTSTRAP)
        gate, = draft["itemData"]["operationPayload"]["steps"]
        self.assertEqual([], gate.pop("elseSteps"))
        self.assertEqual([], candidate(draft, None)["itemData"]["operationPayload"]["steps"][0]["elseSteps"])


class ActionEvidenceTests(unittest.TestCase):
    def setUp(self):
        scratch = Path(__file__).resolve().parents[2] / ".tmp" / "rust-release-tests"
        scratch.mkdir(parents=True, exist_ok=True)
        temp = tempfile.TemporaryDirectory(dir=scratch)
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.item = self.root / "clipboard"
        self.item.mkdir()
        (self.item / "changelog.txt").write_bytes("优化启动\n".encode())

    def verify(self, program, *, action=ACTION, version="0.34.9", **owner):
        text = json.dumps(program, ensure_ascii=False, separators=(",", ":"))
        (self.item / "preview.json").write_bytes(text.encode())
        payload = dict(id=ACTION["sharedActionId"], internalId=ACTION["actionId"], title=ACTION["title"],
                       revision=3, changeLog="优化启动\r\n", data=text, isPublic=True)
        for name, fields in (("before-owner", dict(revision=2)), ("owner", owner)):
            response = dict(isSuccess=True, data={**payload, **fields})
            (self.item / (name + ".json")).write_bytes(json.dumps(response).encode())
        return verify_action_evidence(action, version, self.root)

    def test_native_and_account_steps_for_both_launcher_templates(self):
        for launcher in (LAUNCHER, BOOTSTRAP):
            source = standalone(launcher)
            native = dict(LimitSingleInstance=True, SummaryExpression="", SubPrograms=[],
                          Steps=[native_step(s) for s in source["steps"]],
                          Variables=[dict(Key="packagePath", Type=0, SaveState=False, DefaultValue=None)])
            for program in (source, native):
                with self.subTest(launcher=launcher, native="Steps" in program):
                    result = self.verify(program)
                    self.assertEqual(launcher, result["launcherVersion"])
                    self.assertEqual(HOST, result["hostVersion"])
                    self.assertEqual(0, result["rawSubProgramCount"])
                    self.assertEqual(0, result["uniqueNames"])
                    self.assertEqual(0, result["uniqueIds"])
                    body = json.dumps(program, ensure_ascii=False, separators=(",", ":")).encode()
                    self.assertEqual(len(body), result["bodyUtf8Bytes"])
                    self.assertEqual(hashlib.sha256(body).hexdigest(), result["bodySha256"])

    def test_embedded_graph(self):
        result = self.verify(embedded())
        self.assertEqual("verified", result["status"])
        self.assertEqual(2, result["rawSubProgramCount"])
        self.assertEqual(2, result["uniqueNames"])
        self.assertEqual(2, result["uniqueIds"])
        self.assertEqual(LAUNCHER, result["launcherVersion"])
        self.assertEqual(HOST, result["hostVersion"])

    def test_standalone_host_variable_is_required_by_both_calls(self):
        program = standalone(BOOTSTRAP)
        program["steps"] = clipboard_steps(None, BOOTSTRAP)
        with self.assertRaises(ActionEvidenceError):
            self.verify(program)
        var = dict(key="rust_version", type=0, defaultValue=HOST)
        program["variables"].append(var)
        self.assertEqual(HOST, self.verify(program)["hostVersion"])
        for change in (dict(type=2), dict(defaultValue="0.34.9"), dict(defaultValue=None),
                       dict(defaultValue="0.34.8.0"), dict(saveState=True), dict(isInput=True), dict(isOutput=True)):
            with self.subTest(change=change), self.assertRaises(ActionEvidenceError):
                self.verify(dict(program, variables=[program["variables"][0], {**var, **change}]))
        program["steps"][0]["ifSteps"] = clipboard_steps(HOST, BOOTSTRAP)[0]["ifSteps"]
        with self.assertRaises(ActionEvidenceError):
            self.verify(program)

    def test_both_paths_retain_release_invariants(self):
        for program in (embedded(), standalone()):
            for override in ({"id": ACTION["actionId"]}, {"internalId": ACTION["sharedActionId"]},
                             {"title": "other"}, {"isPublic": False}, {"revision": 2}, {"changeLog": "other"},
                             {"data": json.dumps(program, ensure_ascii=False)}, {"version": "0.34.8"},
                             {"action": dict(ACTION, minimumLauncherVersion=BOOTSTRAP)},
                             {"action": dict(ACTION, expectedLauncherVersion="0.32.27.0")}):
                with self.subTest(embedded=bool(program["subPrograms"]), key=list(override)), \
                        self.assertRaises(ActionEvidenceError):
                    self.verify(program, **override)

    def test_standalone_scope_and_variable(self):
        for overrides in (dict(key="other/clipboard"), dict(command="menu")):
            with self.subTest(overrides=overrides), self.assertRaises(ActionEvidenceError):
                self.verify(standalone(), action=dict(ACTION, **overrides))
        for overrides in (dict(limitSingleInstance=False), dict(limitSingleInstance=1), dict(steps=[]),
                          dict(summaryExpression="custom"), dict(subPrograms=embedded()["subPrograms"]),
                          dict(variables=[]), dict(variables=standalone()["variables"] * 2)):
            with self.subTest(keys=list(overrides)), self.assertRaises(ActionEvidenceError):
                self.verify(dict(standalone(), **overrides))
        for overrides in (dict(type=2), dict(type=False), dict(key="path"), dict(saveState=True),
                          dict(defaultValue="other"), dict(isInput=True)):
            program = standalone()
            program["variables"][0].update(overrides)
            with self.subTest(overrides=overrides), self.assertRaises(ActionEvidenceError):
                self.verify(program)

    def test_steps_must_match_even_when_host_and_launcher_still_parse(self):
        mutations = (
            lambda gate, dep, load: gate.update(disabled=True),
            lambda gate, dep, load: gate.update(Disabled=0),
            lambda gate, dep, load: gate.update(delayMs=False),
            lambda gate, dep, load: gate.update(elseSteps=[load]),
            lambda gate, dep, load: gate.update(elseSteps=None),
            lambda gate, dep, load: gate.pop("elseSteps"),
            lambda gate, dep, load: gate["ifSteps"].reverse(),
            lambda gate, dep, load: gate["ifSteps"].append(dep),
            lambda gate, dep, load: gate["inputParams"]["condition"].update(VarKey="other"),
            lambda gate, dep, load: gate["inputParams"]["condition"].update(Value="ambiguous"),
            lambda gate, dep, load: gate["inputParams"]["condition"].update(
                value=gate["inputParams"]["condition"]["value"] + "\nreturn true;"),
            lambda gate, dep, load: dep.update(DelayMs=50),
            lambda gate, dep, load: dep.update(Disabled=True),
            lambda gate, dep, load: dep.update(stepRunnerKey="sys:assign"),
            lambda gate, dep, load: dep["inputParams"]["packageVersion"].update(value="0.0.0"),
            lambda gate, dep, load: dep["inputParams"]["packageName"].update(value="other"),
            lambda gate, dep, load: dep["inputParams"].pop("stopIfFail"),
            lambda gate, dep, load: dep["outputParams"].update(packagePath="other"),
            lambda gate, dep, load: load.update(ifSteps=[dep]),
            lambda gate, dep, load: load.update(unknown=True),
            lambda gate, dep, load: load["inputParams"].update(extra={"value": ""}),
            lambda gate, dep, load: load["inputParams"]["input"].update(value="return true;"),
            lambda gate, dep, load: load["outputParams"].clear(),
        )
        for launcher in (LAUNCHER, BOOTSTRAP):
            for change in mutations:
                program = standalone(launcher)
                gate, = program["steps"]
                change(gate, *gate["ifSteps"])
                with self.subTest(launcher=launcher, line=change.__code__.co_firstlineno), \
                        self.assertRaises(ActionEvidenceError):
                    self.verify(program)

    def test_embedded_graph_stays_strict(self):
        for change in (lambda core, host: host.update(id=core["id"]),
                       lambda core, host: host.update(name="ceacore_run"),
                       lambda core, host: core.update(steps=[]),
                       lambda core, host: core["variables"][2].update(type=0),
                       lambda core, host: host["variables"][0].update(defaultValue="0.0.0.0"),
                       lambda core, host: host["variables"][1].update(defaultValue=BOOTSTRAP)):
            program = embedded()
            change(*program["subPrograms"])
            with self.subTest(line=change.__code__.co_firstlineno), self.assertRaises(ActionEvidenceError):
                self.verify(program)


if __name__ == "__main__":
    unittest.main()
