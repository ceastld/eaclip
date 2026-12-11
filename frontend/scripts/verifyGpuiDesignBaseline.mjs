// Exercise the actual fixture renderers without a browser, host or clipboard.
// These are approved design contracts, not snapshots of JSX formatting.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";
import ts from "typescript";

const load = path => readFileSync(new URL(path, import.meta.url), "utf8");
const sources = {
  favorites: load("../src/ui/GpuiAlignmentFavoritesStage.tsx"),
  favoriteContent: load("../src/ui/GpuiFavoriteContent.tsx"),
  panel: load("../src/ui/GpuiAlignmentPanelStage.tsx"),
  page: load("../src/ui/GpuiAlignmentPage.tsx"),
  css: load("../src/ui/GpuiAlignmentPage.css"),
};
const tokens = JSON.parse(load("../../ui-design/clip-main.tokens.json"));
const parse = source => ts.createSourceFile("preview.tsx", source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
function find(root, predicate) {
  if (predicate(root)) return root;
  return ts.forEachChild(root, child => find(child, predicate));
}
function declaration(source, name) {
  const ast = parse(source);
  const node = find(ast, node => ts.isVariableDeclaration(node) && node.name.getText(ast) === name);
  assert.ok(node, `Design baseline: missing actual ${name} renderer; update the contract deliberately when refactoring`);
  return { ast, node };
}
const children = node => [node?.children ?? []].flat(Infinity).filter(value => value != null && value !== false);
function icons(node) {
  if (!node || typeof node !== "object") return [];
  if (Array.isArray(node)) return node.flatMap(icons);
  return [...(node.type === "NextIcon" ? [node.props.name] : []), ...children(node).flatMap(icons)];
}
function renderCode(source, context) {
  const code = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.React },
  }).outputText;
  return vm.runInNewContext(code, {
    React: { createElement: (type, props, ...children) => typeof type === "function"
      ? type({ ...props, children }) : ({ type, props: props ?? {}, children }) },
    NextIcon: "NextIcon", tokens, ...context,
  }, { timeout: 1000 });
}
function renderer(source, name, context) {
  const { ast, node } = declaration(source, name);
  return renderCode(`const ${node.getText(ast)};\n${name};`, context);
}
function allDirectory(source) {
  const ast = parse(source);
  const node = find(ast, node => ts.isJsxElement(node) && node.openingElement.tagName.getText(ast) === "button"
    && node.openingElement.attributes.properties.some(attribute => ts.isJsxAttribute(attribute)
      && attribute.name.text === "title" && ts.isStringLiteral(attribute.initializer)
      && attribute.initializer.text === "全部收藏"));
  assert.ok(node, "Design baseline: missing All directory row");
  return { ast, node };
}
function verifyBaseline(input) {
  assert.doesNotMatch(input.css, /\.fav-(?:dir-)?twisty\b/, "Design baseline: retired arrow/placeholder CSS returned");
  const page = parse(input.page);
  for (const name of ["GpuiAlignmentFavoritesStage", "GpuiAlignmentPanelStage"]) {
    assert.ok(find(page, node => ts.isImportDeclaration(node) && node.moduleSpecifier.text === `./${name}`),
      `Design baseline: preview must import current ${name}`);
    assert.ok(find(page, node => ts.isJsxSelfClosingElement(node) && node.tagName.getText(page) === name),
      `Design baseline: preview must render current ${name}`);
  }
  assert.ok(!find(page, node => ts.isImportDeclaration(node)
    && /\/(?:FavoritesPage|PanelOverviewSidebar|PanelContent)$/.test(node.moduleSpecifier.text)),
  "Design baseline: legacy product views must not replace the GPUI fixture stages");

  const child = { id: "child", kind: "folder", name: "子目录", title: "子目录", children: [] };
  const branch = { id: "branch", kind: "folder", name: "目录", title: "目录", children: [child] };
  const leaf = { id: "leaf", kind: "folder", name: "空目录", title: "空目录", children: [] };
  let cases = 0;
  for (const [node, open, expected] of [[branch, false, "folder-closed"], [branch, true, "folder-open"], [leaf, true, "folder-closed"]]) {
    for (const selected of [false, true]) {
      const expanded = new Set(open ? [node.id] : []);
      const sidebar = renderer(input.favorites, "sidebarFolders", {
        sideExpanded: expanded, folder: selected ? node.id : "other", pickSidebarFolder() {},
      })([node], 0)[0];
      assert.deepEqual(icons(sidebar), [expected], "Design baseline: favorites directory has one folder icon driven by expansion, not selection");
      assert.equal(children(sidebar).length, 2, "Design baseline: favorites directory must not reserve an arrow/placeholder column");
      const nested = renderer(input.favorites, "sidebarFolders", {
        sideExpanded: expanded, folder: "other", pickSidebarFolder() {},
      })([node], 1)[0];
      assert.equal(nested.props.style.paddingLeft - sidebar.props.style.paddingLeft, 8,
        "Design baseline: directory levels retain the approved 8 DIP indent");
      const directory = renderer(input.panel, "directory", {
        expanded, scope: { id: selected ? node.id : "other" }, toggleFolder() {}, navigate() {},
      })(node, 0)[0];
      assert.deepEqual(icons(directory), [expected], "Design baseline: panel directory has one folder icon driven by expansion");
      assert.equal(children(directory).length, 2, "Design baseline: panel directory must not reserve a separate arrow column");
      assert.equal(children(children(directory)[0]).length, 1, "Design baseline: panel folder button must not reserve an arrow placeholder");
      cases += 2;
    }
  }
  const { ast, node: all } = allDirectory(input.favorites);
  for (const folder of ["root", "other"]) {
    const row = renderCode(`const item = ${all.getText(ast)};\nitem;`, { folder, setFolder() {}, setSelected() {} });
    assert.deepEqual(icons(row), ["star"]);
    assert.equal(children(row).length, 2, "Design baseline: All must not reserve an arrow/placeholder column");
    cases++;
  }
  function renderRow(node, tree, open) {
    const contentAst = parse(input.favoriteContent);
    const content = find(contentAst, node => ts.isFunctionDeclaration(node) && node.name?.text === "GpuiFavoriteContent");
    assert.ok(content, "Design baseline: missing shared favorite content");
    const GpuiFavoriteContent = renderCode(`${content.getText(contentAst).replace(/^export\s+/, "")}\nGpuiFavoriteContent;`, {
      label: node => node.title, thumbnail: "fixture.png",
    });
    return renderer(input.favorites, "row", {
      tree, expanded: new Set(open ? [node.id] : []), selected: "other",
      display: { detailed: false, showTime: false, showCount: false, hover: [] },
      KIND_ICON: { folder: "folder-closed", text: "text" }, label: node => node.title,
      actions: { toolbar: () => false }, // No hover actions in these directory fixtures.
      GpuiFavoriteContent,
      setSelected() {}, toggle() {}, setFolder() {},
    })({ node, depth: 0, path: [] });
  }
  for (const open of [false, true]) {
    const row = renderRow(branch, true, open);
    assert.deepEqual(icons(row), [open ? "folder-open" : "folder-closed"],
      "Design baseline: folder tree rows must not add a second disclosure icon");
    assert.equal(children(row)[0].type, "button", "Design baseline: retain the keyboard-accessible folder toggle");
    cases++;
  }
  const text = renderRow({ id: "text", kind: "text", title: "文本", updated: 0 }, true, false);
  assert.deepEqual(icons(text), ["text"]);
  assert.equal(children(text).length, 2, "Design baseline: ordinary tree items must not reserve an arrow or empty details column");
  // Navigation arrows are intentional; only duplicate tree disclosure is retired.
  assert.deepEqual(icons(renderRow(branch, false, false)), ["folder-closed", "chevron-right"]);
  return cases + 2;
}

const cases = verifyBaseline(sources);
// Prove the gate catches the former failures using in-memory mutations only.
function mutateIcon(source, name, replacement) {
  const { ast, node } = declaration(source, name);
  const icon = find(node, part => ts.isJsxSelfClosingElement(part) && part.tagName.getText(ast) === "NextIcon");
  assert.ok(icon);
  return source.slice(0, icon.getStart(ast)) + replacement(icon, ast) + source.slice(icon.end);
}
let regressions = 0;
function rejects(changes) {
  assert.throws(() => verifyBaseline({ ...sources, ...changes }), /Design baseline:/,
    "Regression fixture must fail the baseline check");
  regressions++;
}
for (const content of ['<NextIcon name="chevron-right" />', '<span style={{ width: 12 }} />']) {
  rejects({ favorites: mutateIcon(sources.favorites, "sidebarFolders", (icon, ast) => content + icon.getText(ast)) });
}
rejects({ favorites: mutateIcon(sources.favorites, "sidebarFolders", () =>
  '<NextIcon name={folder === node.id ? "folder-open" : "folder-closed"} />') });
rejects({ favorites: mutateIcon(sources.favorites, "row", (icon, ast) => '<NextIcon name="chevron-right" />' + icon.getText(ast)) });
rejects({ panel: mutateIcon(sources.panel, "directory", (icon, ast) => '<NextIcon name="chevron-right" />' + icon.getText(ast)) });
rejects({ panel: mutateIcon(sources.panel, "directory", (icon, ast) => '<span style={{ width: 12 }} />' + icon.getText(ast)) });
{
  const { ast, node } = allDirectory(sources.favorites);
  const icon = find(node, part => ts.isJsxSelfClosingElement(part) && part.tagName.getText(ast) === "NextIcon");
  rejects({ favorites: sources.favorites.slice(0, icon.getStart(ast)) + '<span style={{ width: 12 }} />' + sources.favorites.slice(icon.getStart(ast)) });
}
{
  const { ast, node } = declaration(sources.favorites, "sidebarFolders");
  const inset = find(node, part => ts.isPropertyAssignment(part) && part.name.getText(ast) === "paddingLeft").initializer;
  rejects({ favorites: sources.favorites.slice(0, inset.getStart(ast)) + "2 + depth * 12" + sources.favorites.slice(inset.end) });
}
rejects({ css: sources.css + "\n.fav-dir-twisty { width: 12px; }\n" });
rejects({ page: 'import { PanelOverviewSidebar } from "./PanelOverviewSidebar";\n' + sources.page });
console.log(`GPUI design baseline: ${cases} preview states passed; ${regressions} legacy-style regressions rejected.`);
