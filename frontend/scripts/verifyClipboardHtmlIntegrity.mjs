import assert from "node:assert/strict";
import { clipboardHtmlEditorValue, acceptHtmlEditorChange } from "../src/core/clipboardHtmlEditor.ts";

const fragment = " \r\n<table class=cell><tr><td>中文 🦀</td></tr></table> \t\n";
const document = `<html xmlns:o="urn:schemas-microsoft-com:office:office"><head><style>.cell { color: red; }</style></head><body><!--StartFragment-->${fragment}<!--EndFragment--></body></html>`;
// Deliberately wrong source offsets: preview must not lose the table's '<'.
const raw = `Version:1.0\r\nStartHTML:0000000000\r\nEndHTML:0000000000\r\nStartFragment:0000000001\r\nEndFragment:0000000002\r\n${document}`;
assert.equal(clipboardHtmlEditorValue(raw), fragment);
assert.equal(clipboardHtmlEditorValue(fragment), fragment);
assert.equal(raw.includes("<head><style>"), true, "A view projection must not mutate the original string.");
assert.equal(acceptHtmlEditorChange("api"), false);
assert.equal(acceptHtmlEditorChange("silent"), false);
assert.equal(acceptHtmlEditorChange("user", true), false);
assert.equal(acceptHtmlEditorChange("user"), true);

const headerTemplate = "Version:1.0\r\nStartFragment:0000000000\r\nEndFragment:0000000000\r\n";
const before = "<html><head>中文</head><body>";
const after = "</body></html>";
const start = Buffer.byteLength(headerTemplate + before);
const end = start + Buffer.byteLength(fragment);
const header = headerTemplate.replace("StartFragment:0000000000", `StartFragment:${String(start).padStart(10, "0")}`)
  .replace("EndFragment:0000000000", `EndFragment:${String(end).padStart(10, "0")}`);
assert.equal(clipboardHtmlEditorValue(header + before + fragment + after), fragment,
  "Offsets are UTF-8 bytes, including the multibyte document prefix.");
assert.equal(clipboardHtmlEditorValue("Version:1.0\r\nStartFragment:9999999999\r\nEndFragment:9999999999"), "");
console.log("Clipboard HTML editor projection and user-edit gating: passed");
