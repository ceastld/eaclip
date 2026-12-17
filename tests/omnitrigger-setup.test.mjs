import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import test from 'node:test';
import {execFileSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {crc32} from 'node:zlib';
import {makePackage, validateFields} from '../tools/omnitrigger-favorite/package.mjs';

const paths = Object.freeze({
  cli: 'D:\\本地 工具\\eaclip-cli.exe',
  host: 'D:\\本地 工具\\ClipHost-GPUI.exe',
  dataRoot: 'C:\\本地 数据\\收藏📌',
});
const names = ['action.json', 'check.mjs', 'main.mjs', 'selected.mjs'];
const source = Object.fromEntries(names.map(name => [name,
  readFileSync(new URL('../examples/omnitrigger-favorite/' + name, import.meta.url), 'utf8').replace(/\r\n/g,'\n')]));
const toUrl = text => 'data:text/javascript;base64,' + Buffer.from(text).toString('base64');

// 额外按中央目录回查本地头，CRC 由 Node 独立计算，不依赖生成器内部实现。
function unpack(zip) {
  assert.ok(zip instanceof Uint8Array);
  const bytes = Buffer.from(zip);
  const end = bytes.length - 22;
  const u16 = offset => bytes.readUInt16LE(offset);
  const u32 = offset => bytes.readUInt32LE(offset);
  assert.equal(u32(end), 0x06054b50);
  assert.equal(u32(end + 4), 0);
  assert.equal(u16(end + 8), names.length);
  assert.equal(u16(end + 10), names.length);
  assert.equal(u16(end + 20), 0);
  let central = u32(end + 16);
  assert.equal(central + u32(end + 12), end);
  let local = 0;
  const files = {};
  for (const name of names) {
    assert.equal(u32(central), 0x02014b50);
    assert.equal(u32(central + 42), local);
    assert.equal(u32(local), 0x04034b50);
    assert.deepEqual(bytes.subarray(local + 4, local + 30), bytes.subarray(central + 6, central + 32));
    assert.equal(u16(local + 6), 0x800);
    assert.equal(u16(local + 8), 0);
    assert.equal(u16(local + 28), 0);
    assert.equal(u16(central + 32), 0);
    assert.equal(u16(central + 34), 0);
    const len = u16(local + 26);
    assert.equal(bytes.toString('utf8', central + 46, central + 46 + len), name);
    assert.equal(bytes.toString('utf8', local + 30, local + 30 + len), name);
    const size = u32(local + 18);
    assert.equal(size, u32(local + 22));
    const start = local + 30 + len;
    const data = bytes.subarray(start, start + size);
    assert.equal(crc32(data), u32(local + 14));
    files[name] = new TextDecoder('utf-8', {fatal:true}).decode(data);
    local = start + size;
    central += 46 + len;
  }
  assert.equal(local, u32(end + 16));
  assert.equal(central, end);
  return files;
}

test('标准 ZIP 四个根文件，顺序确定，修改仅限 SETTINGS', () => {
  const zip = makePackage(source, paths);
  assert.deepEqual(zip, makePackage(Object.fromEntries(Object.entries(source).reverse()), paths));
  assert.deepEqual(zip, makePackage(source, paths, false));
  const files = unpack(zip);
  for (const name of ['action.json', 'check.mjs', 'selected.mjs']) assert.equal(files[name], source[name]);
  const body = /^const SETTINGS = \{\n[\s\S]*?^\};/m;
  assert.equal(files['main.mjs'].replace(body, ''), source['main.mjs'].replace(body, ''));
  const manifest = JSON.parse(files['action.json']);
  assert.equal(manifest.id, 'local.capture-favorite');
  assert.deepEqual(manifest.actions.map(a => [a.id, a.entry]), [
    ['capture-favorite', 'main.mjs'], ['check-favorite', 'check.mjs'], ['favorite-selected-png', 'selected.mjs'],
  ]);
  assert.deepEqual(manifest.actions[2], {id:'favorite-selected-png', title:'收藏选中的 PNG 到 Clip',
    version:1, runtime:'script', entry:'selected.mjs', single_instance:true});
  const broken = zip.slice();
  broken[30 + names[0].length] ^= 1;
  assert.throws(() => unpack(broken), assert.AssertionError);
});

test('默认动作包只启用检查，绑定输入不能开启截图或选图', async () => {
  // Windows 允许这些符号。替换字符串、模板或单引号拼接若未转义，会损坏脚本或执行插值。
  const special = {...paths, dataRoot: "C:\\字面量\\$& $1 ' " + String.fromCharCode(96) +
    "$" + "{missingFunction()} \u2028\u2029 A&B %目录% 🚀"};
  const files = unpack(makePackage(source, special));
  const mainUrl = toUrl(files['main.mjs']);
  const entry = await import(mainUrl);
  const check = await import(toUrl(files['check.mjs'].replace("'./main.mjs'", () => JSON.stringify(mainUrl))));
  const selected = await import(toUrl(files['selected.mjs'].replace("'./main.mjs'", () => JSON.stringify(mainUrl))));
  const {config} = await import(toUrl(files['main.mjs'] + '\nexport {SETTINGS as config};'));
  assert.deepEqual(config, {checkEnabled:true, enabled:false, selectionEnabled:false, releaseOnConfirmed:false,
    ...special, parentId:null, title:null});
  const events = [];
  let expectedHostPidSupported = true;
  const ctx = {
    input:{}, apiVersion:1,
    fs:{stat(path) { events.push(path); return {kind:path === special.dataRoot ? 'directory' : 'file'}; }},
    process:{capture(program, args) {
      events.push([program, args]);
      const result = {processId:123, started:false, testProfile:false, executable:special.host,
        dataRoot:special.dataRoot, favoriteImageVersion:1, expectedHostPidSupported};
      return {code:0, stdout:JSON.stringify({ok:true, state:'ready', result}), stderr:''};
    }},
    desktop:{
      checkRaiShotResult() {
        events.push('check');
        return {protocolVersion:1, imageTransport:'owned_png_file', maxPngBytes:67108864,
          maxPixels:32000000, maxLifetimeMs:30000};
      },
      captureRaiShotResult() { events.push('capture'); },
      releaseRaiShotResult() { events.push('release'); },
    },
  };
  assert.equal(entry.main(ctx).state, 'disabled');
  assert.equal(selected.main(ctx).state, 'disabled');
  assert.equal(events.length, 0);
  assert.equal(check.main(ctx).state, 'ready');
  assert.deepEqual(events, [special.cli, special.host, special.dataRoot,
    [special.cli, ['status', '--expected-data-root', special.dataRoot, '--host', special.host,
      '--no-start', '--timeout-ms', '1500', '--json']], 'check']);
  events.length = 0;
  expectedHostPidSupported = undefined;
  const unsupported = check.main(ctx);
  assert.deepEqual([unsupported.state, unsupported.clip.state], ['blocked', 'favorite_image_unsupported']);
  assert.equal(events.includes('capture'), false);
  assert.equal(events.includes('release'), false);
  events.length = 0;
  ctx.input = {enabled:true, selectionEnabled:true, releaseOnConfirmed:true};
  assert.equal(entry.main(ctx).state, 'disabled');
  assert.equal(selected.main(ctx).state, 'disabled');
  assert.equal(check.main(ctx).state, 'invalid_input');
  assert.deepEqual(events, []);
});

test('显式选图只修改 selectionEnabled，不改变截图、自动释放和路径', async () => {
  const enabled = unpack(makePackage(source, paths, true));
  const defaults = unpack(makePackage(source, paths));
  for (const name of names) {
    const expected = name === 'main.mjs'
      ? defaults[name].replace('  selectionEnabled: false,', '  selectionEnabled: true,')
      : defaults[name];
    assert.equal(enabled[name], expected);
  }
  const {config, main} = await import(toUrl(enabled['main.mjs'] + '\nexport {SETTINGS as config};'));
  assert.deepEqual(config, {checkEnabled:true, enabled:false, selectionEnabled:true, releaseOnConfirmed:false,
    ...paths, parentId:null, title:null});
  assert.equal(main({input:{}}).state, 'disabled');
  const entry = await import(toUrl(enabled['selected.mjs'].replace("'./main.mjs'",
    () => JSON.stringify(toUrl(enabled['main.mjs'])))));
  const png = 'D:\\合成 图片\\示例.png';
  const events = [];
  const ctx = {
    input:{}, apiVersion:1,
    desktop:{explorerContext() { return {currentDirectory:'D:\\合成 图片', selectedPaths:[png]}; }},
    fs:{stat(path) { return {kind:path === paths.dataRoot ? 'directory' : 'file'}; }},
    process:{capture(program, args) {
      events.push([program, ...args.slice(0, 3)]);
      const result = args[0] === 'status'
        ? {ok:true, state:'ready', result:{processId:123, started:false, testProfile:false,
          executable:paths.host, dataRoot:paths.dataRoot, favoriteImageVersion:1, expectedHostPidSupported:true}}
        : {ok:true, state:'inspected', submitted:false, result:{scope:'local_png', schemaVersion:1,
          requestId:'a'.repeat(32), sha256:'b'.repeat(64), byteLength:123, width:5, height:7}};
      return {code:0, stdout:JSON.stringify(result), stderr:''};
    }},
    ui:{choose() { events.push('confirm'); return {status:'cancelled', reason:'dismissed'}; }},
  };
  assert.equal(entry.main(ctx).state, 'cancelled');
  assert.deepEqual(events, [
    [paths.cli, 'status', '--expected-data-root', paths.dataRoot],
    [paths.cli, '--json', 'inspect-image', png], 'confirm',
  ]);
});

test('按实际 main.mjs 正常模式核对路径和可执行文件名，错误仅归到对应字段', async () => {
  const original = await import(toUrl(source['main.mjs']));
  const cases = [
    ['cli', 'd:\\深目录\\EaClip-CLI.EXE', true],
    ['host', 'D:\\Clip\\cliphost-app.exe', true],
    ['host', 'E:\\Clip\\CLIPHOST-GPUI.EXE', true],
    ['host', 'D:\\Clip\\cliphost_core-abcdef123456.exe', false],
    ['host', paths.cli, false], ['cli', paths.host, false],
    ['cli', paths.cli + ' --json', false], ['cli', paths.cli + '.bak', false],
    ['dataRoot', 'D:\\' + 'a'.repeat(32764), true],
    ['dataRoot', 'D:\\' + 'a'.repeat(32765), false],
    ['dataRoot', 'F:\\存档\\a.b.c', true],
    ...['', 'D:\\', '\\\\?\\D:\\data', '\\\\server\\share', 'D:/data', 'D:relative',
      '..\\data', 'D:\\a\\..\\b', 'D:\\a\\.\\b', 'C:\\a\\\\b', 'C:\\a\\', ' D:\\data',
      'D:\\data ', 'D:\\dir.\\a', 'D:\\foo:bar', 'C:\\a"b', 'C:\\a\nb', 'E:\\a\0b',
      'D:\\a\ud800b', 'D:\\a\udfffb', 'D:\\con.txt', 'D:\\conout$', 'D:\\com¹.doc',
      'D:\\lpt0', 'D:\\OneDrive - demo\\a', 'C:\\Dropbox\\dir', 'C:\\Google Drive\\dir',
      'C:\\iCloud Drive\\dir', null, 123, {}].map(value => ['dataRoot', value, false]),
  ];
  for (const [key, value, valid] of cases) {
    const fields = {...paths, [key]:value};
    const settings = {checkEnabled:true, enabled:false, selectionEnabled:false, releaseOnConfirmed:false,
      ...fields, parentId:null, title:null};
    const result = original.runFavoriteCheck({input:{}}, settings);
    assert.equal(result.state !== 'invalid_input', valid);
    assert.deepEqual(Object.keys(validateFields(fields)), valid ? [] : [key]);
    if (valid) assert.ok(makePackage(source, fields).length);
    else assert.throws(() => makePackage(source, fields), safeError);
  }
  assert.deepEqual(validateFields(paths), {});
  assert.deepEqual(Object.keys(validateFields({})), ['cli', 'host', 'dataRoot']);
});

function safeError(error) {
  return error instanceof Error && /[\u4e00-\u9fff]/.test(error.message) &&
    !/PRIVATE|[\\/]|[a-z]:/i.test(error.message);
}

test('拒绝缺字段、多余开关、访问器、非纯对象与可疑来源，不执行 getter 或泄露路径', () => {
  let reads = 0;
  const getter = {get() { reads++; throw new Error('D:\\PRIVATE'); }};
  for (const fields of [null, [], Object.create(paths), {cli:paths.cli, host:paths.host},
    {...paths, enabled:true}, {...paths, selectionEnabled:true}, {...paths, checkEnabled:false}, {...paths, parentId:null},
    {...paths, releaseOnConfirmed:true}, {...paths, [Symbol()]:true}, {...paths, CLI:paths.cli},
    Object.defineProperty({...paths}, 'host', getter),
    Object.defineProperty({...paths}, 'title', {value:'D:\\PRIVATE'}),
    new Proxy({}, {getPrototypeOf(){ throw new Error('D:\\PRIVATE'); }})]) {
    const errors = validateFields(fields);
    assert.ok(Object.values(errors).length);
    assert.ok(Object.values(errors).every(message => safeError(new Error(message))));
    assert.throws(() => makePackage(source, fields), safeError);
  }
  const main = source['main.mjs'];
  for (const option of [null, 'true', 'false', 1, 0, [], Object.defineProperty({}, 'selectionEnabled', getter)]) {
    assert.throws(() => makePackage(source, paths, option), safeError);
  }
  for (const invalid of [null, [], {}, {...source, '../D:/PRIVATE':'x'},
    Object.defineProperty({...source}, 'check.mjs', getter),
    Object.defineProperty({...source}, 'selected.mjs', getter),
    {...source, 'selected.mjs':undefined},
    {...source, 'action.json':null}, {...source, 'main.mjs':main.replaceAll('\n', '\r\n')},
    {...source, 'main.mjs':main.replace('enabled: false', 'enabled: true')},
    {...source, 'main.mjs':main.replace('selectionEnabled: false', 'selectionEnabled: true')},
    {...source, 'main.mjs':main.replace('const SETTINGS', 'const OTHER')},
    {...source, 'main.mjs':main + '\nconst SETTINGS = {};\n'}]) {
    assert.throws(() => makePackage(invalid, paths), safeError);
  }
  assert.equal(reads, 0);
});

function generatedPage() {
  const build = new URL('../tools/omnitrigger-favorite/build.mjs', import.meta.url);
  return execFileSync(process.execPath, [fileURLToPath(build)], {encoding:'utf8'});
}

test('单文件配置页内联仓库中的空白示例，支持断网打开', () => {
  const page = generatedPage();
  assert.match(page,/connect-src 'none'/);
  assert.ok(!page.includes('\r'));
  assert.doesNotMatch(page,/<script src|<link |\bimport\s*\(|\/\*PACK\*\//i);
  assert.equal(page.split('<script>').length,2);
  assert.match(page, /<input id="selectionEnabled" type="checkbox" aria-describedby="selection-hint">启用资源管理器选图收藏/);
  assert.match(page, /仅限一张本地 PNG。确认后保存副本，无需 RaiShot，截图仍关闭/);
  assert.ok(page.includes(JSON.stringify(source).replaceAll('<','\\u003c')));
  assert.doesNotThrow(() => new Function(page.split('<script>')[1].split('</script>')[0]));
});

test('生成页按当前勾选状态下载，清空与离开页面均恢复只检查', async () => {
  const page = generatedPage();
  const controls = Object.fromEntries([...page.matchAll(/\bid="([^"]+)"/g)].map(([,id]) => [id, {
    value:'', checked:false, dataset:{}, classList:{toggle(){}}, setAttribute(){}, focus(){},
    addEventListener(event, handler) { this[event] = handler; },
  }]));
  const selection = controls.selectionEnabled;
  controls.paths.reset = () => {
    for (const k of Object.keys(paths)) controls[k].value = '';
    selection.checked = false;
  };
  const win = {addEventListener(event, handler) { this[event] = handler; }};
  let blob;
  const urls = {createObjectURL(value) { blob = value; return 'blob:test'; }, revokeObjectURL(){}};
  const doc = {
    getElementById:id=>controls[id], body:{append(){}},
    createElement() { return {click(){ assert.equal(this.download, 'omnitrigger-favorite.zip'); }, remove(){}}; },
  };
  const script = new Function('document', 'window', 'URL', 'setTimeout', page.split('<script>')[1].split('</script>')[0]);
  script(doc, win, urls, fn => fn());
  for (const enabled of [false, true, false, true]) {
    for (const [k,value] of Object.entries(paths)) controls[k].value = value;
    selection.checked = enabled;
    selection.change();
    assert.equal(controls.status.textContent, '');
    assert.equal(controls['capture-steps'].hidden, enabled);
    assert.equal(controls['selection-steps'].hidden, !enabled);
    controls.paths.submit({preventDefault(){}});
    assert.equal(controls.count.textContent, '3 / 3');
    assert.deepEqual(new Uint8Array(await blob.arrayBuffer()), makePackage(source, paths, enabled));
    assert.match(controls.status.textContent, enabled ? /启用选图收藏/ : /只开启检查/);
  }
  controls.clear.onclick();
  assert.equal(selection.checked, false);
  assert.equal(controls.mode.textContent, '只开启检查');
  assert.equal(controls.count.textContent, '0 / 3');
  selection.checked = true;
  selection.change();
  win.pagehide();
  win.pageshow();
  assert.equal(selection.checked, false);
  assert.equal(controls.status.textContent, '');
  assert.equal(controls.mode.textContent, '只开启检查');
});
