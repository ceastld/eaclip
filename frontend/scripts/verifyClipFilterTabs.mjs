// Exercise the production category model without a host or application data.
// Run: node --experimental-strip-types scripts/verifyClipFilterTabs.mjs
import assert from "node:assert/strict";
import {
  CLIP_FILTER_TYPE_OPTIONS,
  changeClipFilterTabType,
  cloneDefaultClipFilterTabs,
  createClipFilterTab,
  getClipFilterTabDisplayName,
  parseClipFilterTabs,
  resolveClipFilterTypeOption,
  serializeClipFilterTabs
} from "../src/core/clipFilterTabs.ts";

const roundTrip = tabs => parseClipFilterTabs(serializeClipFilterTabs(tabs));
const defaults = cloneDefaultClipFilterTabs();
assert.ok(defaults.every(tab => tab.displayName === ""));
assert.deepEqual(defaults.map(getClipFilterTabDisplayName), ["默认", "文本", "富文本", "图片", "文件", "网址"]);
assert.deepEqual(defaults.map(tab => tab.type), ["all", "text", "richtext", "image", "file", "url"]);
assert.equal(defaults.at(-1).itemType, 0x80);
assert.equal(resolveClipFilterTypeOption("url", 0).itemType, 0x80);
assert.equal(resolveClipFilterTypeOption("", 0x80).type, "url");
assert.ok(roundTrip(defaults).every(tab => tab.displayName === ""));
assert.equal(new Set(defaults.map(tab => tab.id)).size, defaults.length);

for (const option of CLIP_FILTER_TYPE_OPTIONS) {
  const tab = createClipFilterTab(option.type);
  assert.equal(tab.displayName, "", "new tabs must retain automatic naming");
  assert.equal(getClipFilterTabDisplayName(tab), option.defaultName);
  const changed = changeClipFilterTabType(tab, "image");
  assert.equal(changed.displayName, "");
  assert.equal(getClipFilterTabDisplayName(changed), "图片");
  assert.equal(changed.id, tab.id, "changing type must preserve tab identity");
}

// Existing names, including names equal to old automatic labels or pinned labels,
// are explicit user values. Changing type never guesses whether they were edited.
for (const name of ["文本", "默认", "置顶", "星标", "网址", "URLs", "Work notes", " Notes "]) {
  const tab = { ...createClipFilterTab("text"), displayName: name };
  const loaded = roundTrip([tab])[0];
  assert.equal(loaded.displayName, name);
  assert.equal(changeClipFilterTabType(loaded, "image").displayName, name);
  assert.equal(changeClipFilterTabType(loaded, "url").displayName, name);
  assert.equal(getClipFilterTabDisplayName(loaded), name.trim());
  const cleared = roundTrip([{ ...loaded, displayName: "" }])[0];
  assert.equal(cleared.displayName, "");
  assert.equal(getClipFilterTabDisplayName(cleared), "文本");
}

// A trailing space in an in-progress name must survive the editor's render cycle.
assert.equal(roundTrip([{ ...createClipFilterTab(), displayName: "Work " }])[0].displayName, "Work ");
assert.equal(getClipFilterTabDisplayName({ ...createClipFilterTab("image"), displayName: "  " }), "图片");

const normal = { ...createClipFilterTab("text"), displayName: "置顶" };
const legacy = parseClipFilterTabs(JSON.stringify([
  normal,
  { ...createClipFilterTab(), type: "star", displayName: "Pinned" },
  { ...createClipFilterTab(), starType: 1, displayName: "Starred" }
]));
assert.deepEqual(legacy, [normal], "only explicit star filters are omitted, never ordinary tab names");
console.log("Clipboard category automatic names, explicit-name preservation, and legacy filter checks passed.");
