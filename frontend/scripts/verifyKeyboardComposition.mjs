// Exercise the rendered rename component's actual Enter handler, without a
// browser or a host. Run: node scripts/verifyKeyboardComposition.mjs
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import vm from "node:vm";
import { build } from "esbuild";

const compiled = await build({
  entryPoints: [fileURLToPath(new URL("../src/ui/FavoriteTitleRenameDialog.tsx", import.meta.url))],
  bundle: true, write: false, format: "iife", globalName: "rename",
  define: { "process.env.NODE_ENV": '"production"' }
});
const context = vm.createContext({});
vm.runInContext(compiled.outputFiles[0].text, context);
function findInput(node) {
  if (!node || typeof node !== "object") return null;
  if (node.type === "input") return node;
  for (const child of [node.props?.children].flat()) {
    const input = findInput(child);
    if (input) return input;
  }
  return null;
}
let submitted = 0;
const render = busy => findInput(context.rename.FavoriteTitleRenameDialog({
  target: { id: "fixture", title: "原名" }, title: "新名", busy,
  onTitleChange() {}, onClose() {}, onSubmit() { submitted++; }
}));
const input = render(false);
assert.ok(input);
for (const nativeEvent of [{ isComposing: true, keyCode: 13 }, { isComposing: false, keyCode: 229 }]) {
  let prevented = false;
  input.props.onKeyDown({ key: "Enter", nativeEvent, preventDefault() { prevented = true; } });
  assert.equal(submitted, 0, "IME confirmation must not submit the rename");
  assert.equal(prevented, false, "The composition must keep the key's default handling");
}
let prevented = false;
input.props.onKeyDown({ key: "Enter", nativeEvent: { isComposing: false, keyCode: 13 }, preventDefault() { prevented = true; } });
assert.equal(submitted, 1, "Ordinary Enter must still submit");
assert.equal(prevented, true);
render(true).props.onKeyDown({ key: "Enter", nativeEvent: {}, preventDefault() {} });
assert.equal(submitted, 1, "A busy rename must not be submitted again");
console.log("Rename IME/ProcessKey, ordinary Enter and busy-state regression checks passed");
