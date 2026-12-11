// Run production highlighting/category detection with the native host's fixtures.
// Run: node --experimental-strip-types scripts/verifyContentLinks.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";
import * as bareHttpLinks from "../src/core/bareHttpLinks.ts";
const { collectBareHttpLinks } = bareHttpLinks;

const jsx = (type, props) => ({ type, props: props ?? {} });
const context = vm.createContext({ URL, window: { open() {} } });
const code = ts.transpileModule(readFileSync(new URL("../src/ui/clipInlineLinkRender.tsx", import.meta.url), "utf8"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.ReactJSX }
}).outputText;
const exports = {};
const httpExports = {};
const httpCode = ts.transpileModule(readFileSync(new URL("../src/core/contentHttpLinks.ts", import.meta.url), "utf8"), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }
}).outputText;
vm.runInContext(`(function(exports,require){${httpCode}\n})`, context)(httpExports, name => {
  if (name === "./bareHttpLinks") return bareHttpLinks;
  throw Error(`Unhandled production HTTP dependency: ${name}`);
});
const require = name => {
  if (name === "react/jsx-runtime") return { jsx, jsxs: jsx };
  if (name === "../core/contentHttpLinks") return httpExports;
  if (name === "../core/colorInlineTokens") return { renderTextWithInlineColorSwatches: text => [text] };
  if (name === "./clipListItemFaIcons") return {};
  throw Error(`Unhandled production dependency: ${name}`);
};
vm.runInContext(`(function(exports,require){${code}\n})`, context)(exports, require);

function renderedLinks(text) {
  return exports.renderHighlightedTextWithLinks(text, () => {}).filter(node => typeof node.type === "function");
}

function plainText(node) {
  if (typeof node === "string") return node;
  if (Array.isArray(node)) return node.map(plainText).join("");
  return plainText(node?.props?.children ?? "");
}

const sharedCases = JSON.parse(readFileSync(new URL("../../host/crates/cliphost-core/data/content-link-cases.json", import.meta.url), "utf8"));
for (const { text, links } of sharedCases) {
  assert.equal(plainText(exports.renderHighlightedTextWithLinks(text, () => {})), text, `Rendering must preserve source text: ${text}`);
  const actual = renderedLinks(text).filter(node => node.props.kind === "http")
    .map(node => ({ label: plainText(node.props.children), target: node.props.title }));
  assert.deepEqual(Array.from(actual), links, text);
  assert.equal(exports.hasInlineHttpLink(text), links.length > 0, text);
}

const cases = [
  ["www.baidu.com", ["https://www.baidu.com/"]],
  ["WWW.BAIDU.COM/a?q=hello#part", ["https://www.baidu.com/a?q=hello#part"]],
  ["标题\nexample.com\n其他文字", ["https://example.com/"]],
  ["访问（www.baidu.com），再看 example.org。", ["https://www.baidu.com/", "https://example.org/"]],
  ["Visit(www.baidu.com)", ["https://www.baidu.com/"]],
  ["网址 https://example.com，下一段", ["https://example.com/"]],
  ["www.例子.中国", ["https://www.xn--fsqu00a.xn--fiqs8s/"]],
  ["www.example.com:65535/a?x=1&y=2", ["https://www.example.com:65535/a?x=1&y=2"]],
  ["Readme.md script.rs archive.zip image.mov example.invalid 1.2.3.4 localhost", []],
  ["foo@example.com foo@www.baidu.com ftp://www.baidu.com /tmp/www.baidu.com", []],
  ["ftp://host?www.baidu.com /tmp/(www.baidu.com) C:\\work\\www.baidu.com", []],
  ["www.example.com:0 www.example.com:65536 www.example.com:abc www.example.com:-1", []],
  ["www.-example.com www.example-.com www.foo_bar.com www..example.com", []],
  ["例子.中国 foo。com key=example.com", []],
  ["www.example.com%2fattack.com www.example.com\\folder", []],
  ["https://example.com/a?next=www.baidu.com", ["https://example.com/a?next=www.baidu.com"]],
  ["www.example.zip", ["https://www.example.zip/"]],
  ["ftp://[label](https://example.com)", ["https://example.com/"]],
  ["[a](../relative\\path)[b](www.baidu.com)", ["https://www.baidu.com/"]],
  ["[a](www.baidu.com) other\\file", ["https://www.baidu.com/"]],
  ["https://example.com C:\\work\\report.txt", ["https://example.com/"]]
];
for (const [text, expectedHrefs] of cases) {
  assert.equal(exports.hasInlineHttpLink(text), expectedHrefs.length > 0, text);
  const actual = renderedLinks(text).filter(node => node.props.kind === "http").map(node => node.props.title);
  assert.deepEqual(Array.from(actual), expectedHrefs, text);
}

// Scheme-free highlights exclude sentence punctuation and keep source indices.
for (const text of ["（www.baidu.com）。", "😀 www.baidu.com,", "Visit(www.baidu.com)"]) {
  const [match] = collectBareHttpLinks(text);
  assert.equal(match.label, "www.baidu.com");
  assert.equal(text.slice(match.start, match.end), match.label);
}
assert.ok(renderedLinks("C:\\work\\report.txt").some(node => node.props.kind === "path"), "Windows path highlighting is preserved");
for (const text of ["[x](".repeat(25_000), "[".repeat(100_000), "ordinary?words".repeat(10_000), "x(".repeat(50_000), "**words ".repeat(12_500), "user@" + "[x](www.baidu.com)".repeat(5_000)]) {
  assert.equal(httpExports.collectContentHttpLinks(text).links.length, 0, `Malformed ${text.length}-character text must remain plain`);
}
console.log(`Content link rendering/category checks passed (${sharedCases.length} shared native cases, ${cases.length} focused cases plus label/path checks).`);
