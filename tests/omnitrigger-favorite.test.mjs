import test from 'node:test';
import assert from 'node:assert/strict';
import {main, runFavoriteCheck, runFavoriteImage, runSelectedImage} from '../examples/omnitrigger-favorite/main.mjs';
import {main as check} from '../examples/omnitrigger-favorite/check.mjs';
import {main as selected} from '../examples/omnitrigger-favorite/selected.mjs';

// 全部为合成值。只有这里的内存对象提供 SDK，测试不读取任何示例路径。
const requestId = '01abcd23'.repeat(4);
const favoriteId = 'af'.repeat(16);
const sha256 = '98ef'.repeat(16);
const path = 'D:\\运行 & 测试\\raishot-results\\capture-' + requestId + '\\image.png';
const config = {
  enabled: true, releaseOnConfirmed: true, cli: 'D:\\Clip 工具\\cli\\eaclip-cli.exe',
  host: 'D:\\Clip 工具\\cliphost-app.exe', dataRoot: 'C:\\数据 & 样本\\No.1',
  parentId: null, title: null,
};

function setup(overrides = {}) {
  const settings = {...config, ...overrides};
  const log = {stat: [], status: [], capture: [], import: [], lookup: [], release: []};
  const image = {path, fileName: 'image.png', format: 'png', width: 160, height: 90, byteLength: '12345', sha256};
  const capture = {requestId, status: 'completed', completionScope: 'png_file_only',
    automaticClipboardWritten: false, automaticHistoryAdded: false, sourceBusinessComplete: false,
    sourceAutoAdsorbVerified: false, retention: 'caller_owned_until_explicit_release', retryAllowed: false,
    image, errorCode: null, warningCode: null, imageEffectState: 'confirmed', artifactVerified: true};
  const result = {requestId, favoriteId, schemaVersion: 1, scope: 'favorite_png_verified', sha256,
    byteLength: 12345, width: 160, height: 90, parentId: settings.parentId, replayed: false,
    started: false, testProfile: false, executable: settings.host, dataRoot: settings.dataRoot,
    processId: 721, favoriteImageVersion: 1};
  const ready = {ok: true, state: 'ready', result: {started: false, processId: 721,
    testProfile: settings.host.includes('cliphost_core-'), captureEnabled: false,
    dataRoot: settings.dataRoot, executable: settings.host, favoriteImageVersion: 1, expectedHostPidSupported: true}};
  const receipt = {ok: true, state: 'confirmed', result};
  const release = {requestId, released: true, scope: 'owned_png_file', sessionDirectoryRetained: true};
  const operations = {
    status: () => ({code: 0, stdout: JSON.stringify(ready), stderr: ''}),
    capture: () => capture,
    import: () => ({code: 0, stdout: JSON.stringify(receipt) + '\r\n', stderr: ''}),
    release: () => release,
    stat: p => ({kind: p === settings.dataRoot ? 'directory' : 'file'}),
  };
  const stub = name => (...args) => {
    log[name].push(args);
    return operations[name](...args);
  };
  const ctx = {
    apiVersion: 1, input: {}, fs: {stat: stub('stat')},
    desktop: {captureRaiShotResult: stub('capture'), releaseRaiShotResult: stub('release')},
    process: {capture: (...args) => stub(args[1][0] === 'status' ? 'status' :
      args[1][0] === 'favorite-image-status' ? 'lookup' : 'import')(...args)},
  };
  return {settings, log, capture, image, receipt, ready, result, release, operations, ctx,
    run: () => runFavoriteImage(ctx, settings)};
}

const fault = () => {throw new Error('timeout: 私密字段');};

const chosen = 'D:\\原图 & 样本\\--图片 100% 📸.PNG';
function explorer(overrides = {}) {
  const f = setup({selectionEnabled: true, ...overrides});
  f.selection = {currentDirectory: 'D:\\原图 & 样本', selectedPaths: [chosen]};
  f.info = {scope: 'local_png', schemaVersion: 1, requestId, sha256, byteLength: 12345, width: 160, height: 90};
  f.inspection = {ok: true, state: 'inspected', submitted: false, result: f.info};
  Object.assign(f.log, {selection: [], choose: [], inspect: [], notify: []});
  const wrap = name => (...args) => {
    f.log[name].push(args);
    return f.operations[name](...args);
  };
  Object.assign(f.operations, {
    selection: () => f.selection,
    inspect: () => ({code: 0, stdout: JSON.stringify(f.inspection), stderr: ''}),
    choose: () => ({status: 'selected', id: 'save'}),
    notify: () => ({submitted: true}),
  });
  f.ctx.desktop.explorerContext = wrap('selection');
  f.ctx.ui = {choose: wrap('choose'), notify: wrap('notify')};
  const capture = f.ctx.process.capture;
  f.ctx.process.capture = (...args) => args[1][1] === 'inspect-image' ? wrap('inspect')(...args) : capture(...args);
  f.run = () => runSelectedImage(f.ctx, f.settings);
  return f;
}

test('选图独立启用，绑定不能指定路径，关闭入口不访问资源管理器', () => {
  const f = explorer({selectionEnabled: false});
  f.ctx.input = {path: chosen, selectionEnabled: true};
  assert.equal(selected(f.ctx).state, 'disabled');
  assert.equal(f.run().state, 'disabled');
  f.settings.selectionEnabled = true;
  assert.equal(f.run().state, 'invalid_input');
  assert.ok(Object.values(f.log).every(events => !events.length));
});

test('选图只认单张本地 PNG，拒绝云盘、设备路径、虚拟项、目录和不可见的方向控制符', () => {
  for (const paths of [[], [chosen, chosen], [null], ['图片.png'], ['C:\\无扩展名'], ['D:\\.png'],
    ['D:\\图.png.txt'], ['D:\\图.jpg'], ['D:\\OneDrive - team\\图.png'], ['D:\\Dropbox\\图.png'],
    ['D:\\dir\\..\\图.png'], ['\\\\server\\dir\\图.png'], ['D:\\con.png'], ['D:\\图.png:foo.png'],
    ['D:\\图\u202e.png'], ['D:\\图\u2028.png']]) {
    const f = explorer();
    f.selection.selectedPaths = paths;
    assert.equal(f.run().state, 'invalid_selection');
    assert.equal(f.log.stat.length + f.log.inspect.length + f.log.import.length, 0);
  }
  for (const stat of [fault, () => ({kind:'directory'}), () => ({kind:'missing'})]) {
    const f = explorer();
    f.operations.stat = stat;
    assert.equal(f.run().state, 'invalid_selection');
    assert.equal(f.log.status.length + f.log.inspect.length + f.log.import.length, 0);
  }
});

test('选图先核实 Clip，拒绝错误范围、非只读、坏摘要、异常尺寸、重复 JSON 键和旧 CLI', () => {
  const off = explorer();
  off.ready.result.favoriteImageVersion = 0;
  assert.equal(off.run().state, 'favorite_image_unsupported');
  assert.equal(off.log.inspect.length, 0);
  for (const change of [
    f => { f.inspection.submitted = true; }, f => { f.inspection.state = 'validated'; },
    f => { f.info.scope = 'other'; }, f => { f.info.schemaVersion = '1'; },
    f => { f.info.sha256 = sha256.toUpperCase(); }, f => { f.info.requestId = ''; },
    f => { f.info.byteLength = '12345'; }, f => { f.info.byteLength = 56; },
    f => { f.info.byteLength = 33554433; }, f => { f.info.height = 0; },
    f => { f.info.width = 65536; }, f => { f.info.width = 6000; f.info.height = 6000; },
    f => { f.operations.inspect = fault; },
    f => { f.operations.inspect = () => ({code: 2, stdout: JSON.stringify(f.inspection), stderr: ''}); },
    f => { f.operations.inspect = () => ({code: 0, stdout: '{"ok":false,' + JSON.stringify(f.inspection).slice(1), stderr: ''}); },
  ]) {
    const f = explorer();
    change(f);
    assert.equal(f.run().state, 'inspection_failed');
    assert.equal(f.log.inspect.length, 1);
    assert.equal(f.log.choose.length + f.log.import.length + f.log.release.length, 0);
  }
});

test('取消、超时、窗口失焦、选区与目录变化均不导入，更不从剪贴板或截图重试', () => {
  for (const [choose, state] of [
    [() => ({status:'cancelled',reason:'timeout'}), 'cancelled'],
    [() => ({status:'selected',id:'cancel'}), 'cancelled'],
    [() => ({status:'selected',id:'unknown'}), 'cancelled'],
    [fault, 'confirmation_failed'],
    ...[
      f => { f.selection.selectedPaths = ['D:\\另一张.png']; },
      f => { f.selection.currentDirectory = null; },
      f => { f.operations.selection = fault; },
      f => { f.operations.stat = fault; },
    ].map(change => [f => { change(f); return {status:'selected',id:'save'}; }, 'selection_changed']),
  ]) {
    const f = explorer();
    f.operations.choose = () => choose(f);
    assert.equal(f.run().state, state);
    assert.equal(f.log.import.length + f.log.capture.length + f.log.release.length, 0);
  }
});

test('选图保存只接受两个自有字段的确认回执，拒绝矛盾、隐藏或继承的字段', () => {
  const save = {status: 'selected', id: 'save'};
  for (const choice of [
    {...save, reason: 'timeout'},
    Object.defineProperty({...save}, 'reason', {value: 'dismissed'}),
    {...save, [Symbol('extra')]: true},
    Object.assign(Object.create({id: 'save'}), {status: 'selected', reason: 'timeout'}),
    {status: 'selected', get id() { return 'save'; }},
  ]) {
    const f = explorer();
    f.operations.choose = () => choice;
    const result = f.run();
    assert.equal(f.log.choose.length, 1);
    assert.equal(f.log.import.length, 0);
    assert.equal(f.log.selection.length, 1);
    assert.equal(result.state, 'cancelled');
  }
});

test('确认一张原图时复核选区并传入最初的摘要，成功后不释放或删除原图', () => {
  const f = explorer({enabled: false, releaseOnConfirmed: true});
  delete f.ctx.desktop.captureRaiShotResult;
  const result = f.run();
  assert.equal(result.ok, true);
  assert.equal(result.favoriteId, favoriteId);
  assert.equal(f.log.selection.length, 2);
  assert.equal(f.log.stat.filter(([file]) => file === chosen).length, 2);
  assert.deepEqual(f.log.inspect, [[config.cli, ['--json', 'inspect-image', chosen],
    {timeoutMs:5000, allowNonZero:true}]]);
  assert.equal(f.log.choose.length, 1);
  const {items} = f.log.choose[0][0];
  assert.deepEqual(items.map(i => i.id), ['cancel', 'save']);
  assert.match(items[1].description, /--图片 100% 📸\.PNG.*160 × 90.*13 KiB/);
  assert.equal(f.log.import.length, 1);
  assert.deepEqual(f.log.import[0][1], ['favorite-image',chosen,'--request-id',requestId,'--sha256',sha256,
    '--expected-data-root',config.dataRoot,'--host',config.host,'--expected-host-pid','721',
    '--no-start','--timeout-ms','7000','--json']);
  assert.equal(f.log.notify[0][0].level, 'success');
  assert.doesNotMatch(JSON.stringify([result,f.log.notify]), /原图|目录|私密字段|100%/);
  assert.equal(f.log.release.length, 0);
});

test('文件被替换、导入失联或实例不符不会确认、自动重发或释放文件，通知失败不撤销成功', () => {
  for (const [modify, state] of [
    [f => { f.operations.import = () => ({code:2, stdout:JSON.stringify({ok:false, submitted:false,
      state:'failed', error:{code:'invalid_image'}}), stderr:''}); }, 'image_unavailable'],
    [f => { f.operations.import = fault; }, 'import_unconfirmed'],
    [f => { f.result.processId++; }, 'import_unconfirmed'],
    [f => { f.result.width++; }, 'import_unconfirmed'],
    [f => { f.result.sha256 = '0'.repeat(64); }, 'import_unconfirmed'],
    [f => { f.operations.notify = fault; }, 'confirmed'],
  ]) {
    const f = explorer();
    modify(f);
    const result = f.run();
    assert.equal(result.state, state);
    assert.equal(result.retryAllowed, false);
    assert.equal(f.log.import.length, 1);
    assert.equal(f.log.release.length, 0);
    assert.doesNotMatch(JSON.stringify([result,f.log.notify]), /私密字段|原图|100%/);
  }
});

function diagnostic(overrides = {}) {
  const f = setup({checkEnabled: true, ...overrides});
  f.capabilities = {protocolVersion: 1, imageTransport: 'owned_png_file', maxPngBytes: 67108864,
    maxPixels: 32000000, maxLifetimeMs: 30000};
  f.probe = () => f.capabilities;
  f.log.check = [];
  f.ctx.desktop.checkRaiShotResult = (...args) => {
    f.log.check.push(args);
    return f.probe();
  };
  f.check = (profile = 'normal') => {
    const report = runFavoriteCheck(f.ctx, f.settings, profile);
    assert.deepEqual(Object.keys(report).sort(), ['clip','ok','raishot','state']);
    assert.equal(report.ok, report.state === 'ready');
    for (const part of [report.clip, report.raishot]) {
      assert.deepEqual(Object.keys(part).sort(), ['advice','state']);
      assert.match(part.advice, /[\u4e00-\u9fff]/);
    }
    assert.doesNotMatch(JSON.stringify(report), /私密字段|721|\.exe|[A-Z]:|token|processId|stack|stderr|stdout/i);
    assert.deepEqual([f.log.capture, f.log.import, f.log.release], [[], [], []]);
    assert.ok(f.log.status.length <= 1 && f.log.check.length <= 1);
    return report;
  };
  return f;
}

test('检查入口显示当前版本的核对能力，旧版仍可用，不发起收藏或额外查询', () => {
  for (const version of [undefined, 1, '1', 2]) {
    const f = diagnostic();
    f.ready.result.favoriteImageStatusVersion = version;
    const report = f.check();
    assert.equal(report.state, 'ready');
    assert.equal(f.log.status.length, 1);
    assert.match(report.clip.advice, version === 1 ? /自动核对一次/ : /手动查看收藏/);
  }
});

test('检查入口默认关闭，不能用绑定参数指定路径、开关或测试模式', () => {
  const f = diagnostic();
  assert.equal(check(f.ctx).state, 'disabled');
  f.ctx.input = {...config};
  assert.equal(check(f.ctx).state, 'disabled');
  assert.equal(f.check().state, 'invalid_input');
  assert.deepEqual([f.log.stat, f.log.status, f.log.check], [[], [], []]);
  for (const overrides of [{checkEnabled: false}, {cli: 'D:\\OneDrive\\eaclip-cli.exe'}, {host: 'other.exe'},
    {dataRoot: '\\\\network\\data'}, {parentId: '--host'}, {unexpected: '私密字段'}]) {
    const item = diagnostic(overrides);
    const report = item.check();
    assert.equal(report.state, overrides.checkEnabled === false ? 'disabled' : 'invalid_input');
    assert.equal(report.clip.state, 'not_checked');
    assert.equal(report.raishot.state, 'not_checked');
    assert.deepEqual([item.log.stat, item.log.status, item.log.check], [[], [], []]);
  }
});

test('检查和截图分别开启，旧截图绑定不会随检查启用', () => {
  const f = diagnostic({enabled: false});
  assert.equal(f.check().state, 'ready');
  assert.equal(f.run().state, 'disabled');
  assert.deepEqual([f.log.status.length, f.log.check.length, f.log.capture.length], [1, 1, 0]);
  const g = setup();
  assert.equal(runFavoriteCheck(g.ctx, g.settings).state, 'disabled');
  assert.equal(g.run().state, 'confirmed');
});

test('检查只运行一次不启动宿主的 status 和一次无参数的能力查询', () => {
  const f = diagnostic({parentId: '私密字段', title: '私密字段'});
  const report = f.check();
  assert.deepEqual([report.state, report.clip.state, report.raishot.state], ['ready','ready','ready']);
  assert.deepEqual(f.log.stat, [[config.cli], [config.host], [config.dataRoot]]);
  assert.deepEqual(f.log.status, [[config.cli,
    ['status', '--expected-data-root', config.dataRoot, '--host', config.host, '--no-start', '--timeout-ms', '1500', '--json'],
    {timeoutMs: 2500, allowNonZero: true}]]);
  assert.deepEqual(f.log.check, [[]]);
  const original = diagnostic();
  assert.equal(original.run().state, 'confirmed');
  assert.deepEqual(original.log.check, []);
});

test('旧宿主仍可核验 Clip，不调用截图替代能力检查', () => {
  const f = diagnostic();
  delete f.ctx.desktop.checkRaiShotResult;
  const report = f.check();
  assert.deepEqual([report.state, report.clip.state, report.raishot.state], ['unverified','ready','unverified']);
  assert.equal(f.log.status.length, 1);
  const old = diagnostic();
  delete old.ctx.desktop.checkRaiShotResult;
  delete old.ready.result.favoriteImageVersion;
  const out = old.check();
  assert.deepEqual([out.state, out.clip.state, out.raishot.state], ['blocked','favorite_image_unsupported','unverified']);
});

test('旧 CLI 未明确支持锁定预检进程时，检查、截图和选图都提前停止', () => {
  for (const supported of [undefined, false, 'true', 1]) {
    const check = diagnostic();
    check.ready.result.expectedHostPidSupported = supported;
    const report = check.check();
    assert.deepEqual([report.state, report.clip.state], ['blocked', 'favorite_image_unsupported']);
    const capture = setup();
    capture.ready.result.expectedHostPidSupported = supported;
    blocked(capture, 'unavailable', 0, 0);
    const picked = explorer();
    picked.ready.result.expectedHostPidSupported = supported;
    blocked(picked, 'favorite_image_unsupported', 0, 0);
    assert.deepEqual([picked.log.inspect, picked.log.choose], [[], []]);
  }
});

test('检查区分 Clip 路径、实例、协议和故障，另一端仍可独立报告', () => {
  for (const [path, state] of [[config.cli, 'cli_unavailable'], [config.host, 'host_unavailable'],
    [config.dataRoot, 'root_unavailable']]) {
    const f = diagnostic();
    const stat = f.operations.stat;
    f.operations.stat = p => p === path ? fault() : stat(p);
    const report = f.check();
    assert.deepEqual([report.clip.state, report.raishot.state], [state, 'ready']);
    assert.equal(f.log.status.length, 0);
  }
  for (const [code, reason, expected] of [[3, 'not_running', 'not_running'], [4, 'timeout', 'timeout'],
    [6, 'incompatible_protocol', 'incompatible_protocol'], [6, '私密字段', 'status_failed'],
    [4, 'not_running', 'status_failed']]) {
    const f = diagnostic();
    f.operations.status = () => ({code, stderr: '私密字段', stdout: JSON.stringify({ok:false,
      state:'failed', submitted:false, error:{code: reason, message: '私密字段'}})});
    const report = f.check();
    assert.deepEqual([report.state, report.clip.state, report.raishot.state], ['blocked',expected,'ready']);
  }
  for (const [edit, expected] of [
    [f => {f.ready.result.dataRoot = '私密字段';}, 'host_mismatch'],
    [f => {f.ready.result.favoriteImageVersion = 2;}, 'favorite_image_unsupported'],
    [f => {f.operations.status = fault;}, 'status_failed'],
    [f => {f.operations.status = () => ({code:0, stdout:'{"ok":true,"ok":true}', stderr:''});}, 'status_failed'],
    [f => {delete f.ctx.process.capture;}, 'sdk_unavailable'],
  ]) {
    const f = diagnostic();
    edit(f);
    assert.equal(f.check().clip.state, expected);
  }
});

test('RaiShot 仅接受完整且精确的同步能力回执，错误仅传递已知的未开始原因', () => {
  for (const name of ['protocolVersion','imageTransport','maxPngBytes','maxPixels','maxLifetimeMs']) {
    const f = diagnostic();
    f.capabilities[name] = '私密字段';
    assert.equal(f.check().raishot.state, 'invalid_response');
  }
  for (const value of [null, {}, Promise.resolve({}), {token: '私密字段'}]) {
    const f = diagnostic();
    f.probe = () => value?.token ? {...f.capabilities, ...value} : value;
    assert.equal(f.check().raishot.state, 'invalid_response');
  }
  for (const code of ['raishot_unavailable','capture_result_unsupported','capture_result_busy','capture_session_limit',
    'unsupported_platform','native_bridge_unavailable','timeout','cancelled','capture_owned_file_unavailable','私密字段']) {
    for (const effectState of ['not_started','unknown']) {
      const f = diagnostic();
      f.probe = () => {throw Object.assign(new Error('私密字段'), {code, effectState});};
      const report = f.check();
      assert.deepEqual([report.state, report.clip.state], ['blocked','ready']);
      assert.equal(report.raishot.state, effectState === 'not_started' && code !== '私密字段' ? code : 'probe_failed');
    }
  }
  const f = diagnostic();
  delete f.ctx.desktop.releaseRaiShotResult;
  assert.equal(f.check().raishot.state, 'sdk_unavailable');
  assert.deepEqual(f.log.check, []);
});

test('检查测试实例要求显式测试入口、指定宿主及关闭采集的回执', () => {
  const options = {host: 'D:\\测试\\cliphost_core-0123456789abcdef.exe'};
  assert.equal(diagnostic(options).check().state, 'invalid_input');
  assert.equal(diagnostic().check('script-test').state, 'invalid_input');
  const f = diagnostic(options);
  assert.equal(f.check('script-test').state, 'ready');
  assert.equal(f.log.status[0][1][1], '--test-data-root');
  const bad = diagnostic(options);
  bad.ready.result.captureEnabled = true;
  assert.equal(bad.check('script-test').clip.state, 'host_mismatch');
});

function blocked(f, state, captures, imports) {
  const out = f.run();
  assert.equal(out.state, state);
  assert.equal(out.ok, false);
  assert.equal(out.retryAllowed, false);
  assert.equal(out.release, 'not_attempted');
  assert.equal(f.log.capture.length, captures);
  assert.equal(f.log.import.length, imports);
  assert.deepEqual(f.log.release, []);
  assert.doesNotMatch(JSON.stringify(out), /私密字段|\.png|\.exe/);
}

function captureError(code, effectState = 'unknown', method = 'process.capture') {
  return () => {throw Object.assign(new Error('私密字段'), {code, effectState, method});};
}

function ambiguous(code = 4, reason = 'timeout', fields = {}) {
  return () => ({code, stderr:'', stdout:JSON.stringify({ok:false, state:'unknown', submitted:true,
    error:{code:reason, message:'私密字段'}, ...fields})});
}

function recoverable(make = setup, overrides) {
  const f = make(overrides);
  f.ready.result.favoriteImageStatusVersion = 1;
  f.lookup = {ok:true, state:'checked', submitted:false, result:{
    ...f.result, scope:'favorite_png_status', favoriteImageStatusVersion:1, status:'verified',
    testProfile:f.ready.result.testProfile, captureEnabled:false,
  }};
  delete f.lookup.result.replayed;
  f.operations.import = ambiguous();
  f.operations.lookup = () => ({code:0, stderr:'', stdout:JSON.stringify(f.lookup)});
  return f;
}

test('回执丢失后只读核对截图和选图，沿用原参数且不发送图片路径、不重写、不释放', () => {
  const parentId = '本机收藏 & 子目录';
  const title = '私密字段 "图片" %';
  for (const make of [setup, explorer]) {
    for (const fail of [ambiguous(), ambiguous(6, 'transport_error'), captureError('process_timeout'),
      captureError('process_read_failed'), captureError('timeout'), captureError('native_bridge_failed'),
      captureError('desktop_timeout'), captureError('desktop_connection')]) {
      const f = recoverable(make, {parentId, title});
      f.operations.import = fail;
      const notices = [];
      f.ctx.ui = {...f.ctx.ui, notify: note => notices.push(note)};
      const result = f.run();
      assert.deepEqual(result, {ok:true, state:'confirmed', requestId, favoriteId,
        verifiedByLookup:true, retryAllowed:false, release:'not_attempted'});
      assert.deepEqual([f.log.status.length, f.log.capture.length, f.log.import.length, f.log.release.length],
        [1, make === setup ? 1 : 0, 1, 0]);
      assert.deepEqual(f.log.lookup, [[config.cli, [
        'favorite-image-status', '--request-id', requestId, '--sha256', sha256,
        '--parent-id', parentId, '--title', title, '--expected-data-root', config.dataRoot,
        '--host', config.host, '--expected-host-pid', '721', '--no-start', '--timeout-ms', '1800', '--json',
      ], {timeoutMs:2800, allowNonZero:true}]]);
      assert.equal(notices.length, 1);
      assert.equal(notices[0].level, 'success');
      assert.match(notices[0].message, /核对.*已保存.*原图.*保留/);
      assert.doesNotMatch(JSON.stringify(notices), /私密字段|子目录|\.exe|\.png|[a-f0-9]{32}|721/i);
      if (make === explorer) assert.deepEqual([f.log.inspect.length, f.log.choose.length], [1, 1]);
    }
  }
});

test('测试宿主只按原模式核对，旧 CLI 或非数字版本不查状态', () => {
  const test = recoverable(setup, {host:'D:\\测试\\cliphost_core-0123456789abcdef.exe'});
  const out = runFavoriteImage(test.ctx, test.settings, 'script-test');
  assert.equal(out.verifiedByLookup, true);
  const args = test.log.lookup[0][1];
  assert.deepEqual(args.slice(5), ['--test-data-root', config.dataRoot, '--host', test.settings.host,
    '--expected-host-pid', '721', '--no-start', '--timeout-ms', '1800', '--json']);
  assert.deepEqual(test.log.release, []);
  const changed = recoverable(setup, {host:test.settings.host});
  changed.lookup.result.captureEnabled = true;
  assert.equal(runFavoriteImage(changed.ctx, changed.settings, 'script-test').state, 'import_unconfirmed');
  for (const version of [undefined, 0, 2, true, '1']) {
    const f = recoverable();
    f.ready.result.favoriteImageStatusVersion = version;
    blocked(f, 'import_unconfirmed', 1, 1);
    assert.equal(f.log.lookup.length, 0);
  }
});

test('没有提交、取消、拒绝、坏回执或矛盾证据都不补查，写入成功仍按原规则处理', () => {
  const confirmed = recoverable();
  confirmed.operations.import = () => ({code:0, stderr:'', stdout:JSON.stringify(confirmed.receipt)});
  assert.equal(confirmed.run().release, 'confirmed');
  assert.equal(confirmed.log.lookup.length, 0);
  for (const [operation, state = 'import_unconfirmed'] of [
    [ambiguous(5, 'favorite_image_rejected', {state:'failed'}), 'import_rejected'],
    [ambiguous(6, 'host_changed', {state:'failed', submitted:false}), 'host_changed'],
    [ambiguous(2, 'invalid_image', {state:'failed', submitted:false}), 'image_unavailable'],
    [ambiguous(4, 'timeout', {submitted:false})], [ambiguous(4,'timeout',{state:'failed'})],
    [ambiguous(4, 'timeout', {result:confirmed.result})], [ambiguous(4, 'timeout', {ok:true})],
    [ambiguous(6, 'timeout')], [ambiguous(4, 'transport_error')], [ambiguous(6, 'unverified_receipt')],
    [ambiguous(6, 'local_error')], [ambiguous(6, 'incompatible_protocol')], [ambiguous(5, 'remote_error')],
    [captureError('cancelled')], [captureError('process_timeout','not_started')],
    [captureError('timeout','unknown','other')], [captureError('process_invalid_utf8')],
    [captureError('invalid_response')], [fault],
    [() => ({code:4, stderr:'', stdout:'{'})],
    [() => ({...ambiguous()(), stdout:ambiguous()().stdout.replace('{','{"submitted":false,')})],
    [() => ({code:0, stderr:'', stdout:JSON.stringify({...confirmed.receipt, submitted:false})})],
    [() => ({code:0, stderr:'', stdout:JSON.stringify({...confirmed.receipt, result:{...confirmed.result, processId:123}})})],
  ]) {
    const f = recoverable();
    f.operations.import = operation;
    blocked(f, state, 1, 1);
    assert.deepEqual(f.log.lookup, []);
  }
});

test('补查只接受同宿主同目录且原图信息完全相符的 verified，未核实或查询失败不补发', () => {
  for (const changes of [
    {status:'not_found'}, {status:'deleted'}, {status:'changed'}, {status:'unverified'},
    {status:'confirmed'}, {schemaVersion:2}, {scope:'favorite_png_verified'}, {requestId:favoriteId},
    {favoriteId:'not-an-id'}, {sha256:'a'.repeat(64)}, {parentId:'changed'}, {width:90}, {height:160},
    {byteLength:'12345'}, {byteLength:12344}, {replayed:true}, {favoriteImageVersion:0},
    {favoriteImageStatusVersion:undefined}, {favoriteImageStatusVersion:'1'},
    {processId:722}, {testProfile:true}, {started:true}, {dataRoot:'C:\\其他'}, {executable:'D:\\其他.exe'},
  ]) {
    const f = recoverable();
    Object.assign(f.lookup.result, changes);
    blocked(f,'import_unconfirmed',1,1);
    assert.equal(f.log.lookup.length, 1);
  }
  for (const alter of [
    f => {f.lookup.submitted = true;}, f => {delete f.lookup.submitted;}, f => {f.lookup.ok = false;},
    f => {f.lookup.state = 'confirmed';}, f => {f.lookup.error = {code:'timeout'};},
    f => {f.operations.lookup = captureError('process_timeout');},
    f => {f.operations.lookup = () => ({code:6, stdout:JSON.stringify(f.lookup),stderr:''});},
    f => {f.operations.lookup = () => ({code:0, stdout:'{',stderr:''});},
    f => {f.operations.lookup = () => ({code:0, stdout:JSON.stringify(f.lookup)
      .replace('"result":{','"result":{"\\u0073tatus":"deleted",'),stderr:''});},
  ]) {
    const f = recoverable(explorer);
    alter(f);
    blocked(f,'import_unconfirmed',0,1);
    assert.equal(f.log.lookup.length, 1);
    assert.equal(f.log.notify[0][0].level, 'warning');
    assert.doesNotMatch(JSON.stringify(f.log.notify), /私密字段|\.exe|\.png|[a-f0-9]{32}/i);
  }
});

test('入口默认禁用，绑定传入别的路径或打开开关都不会调用 SDK', () => {
  const f = setup();
  f.ctx.input = {...config};
  assert.equal(main(f.ctx).state, 'disabled');
  blocked(f, 'invalid_input', 0, 0);
  assert.deepEqual(f.log.stat, []);
  assert.equal(main({}).state, 'disabled');
});

test('独立 argv 传参，默认保留临时图，不向终态复制正文和路径', () => {
  const f = setup({releaseOnConfirmed: false});
  const out = f.run();
  assert.deepEqual(out, {ok: true, state: 'confirmed', requestId, favoriteId, replayed: false,
    warningCode: null, retryAllowed: false, release: 'not_requested'});
  assert.deepEqual(f.log.stat, [[config.cli], [config.host], [config.dataRoot]]);
  assert.deepEqual(f.log.status, [[config.cli, ['status','--expected-data-root',config.dataRoot,
    '--host',config.host,'--no-start','--timeout-ms','1500','--json'], {timeoutMs: 2500, allowNonZero: true}]]);
  assert.deepEqual(f.log.capture, [[{timeoutMs: 30000}]]);
  assert.deepEqual(f.log.import, [[config.cli, [
    'favorite-image', path, '--request-id', requestId, '--sha256', sha256,
    '--expected-data-root', config.dataRoot, '--host', config.host, '--expected-host-pid', '721',
    '--no-start', '--timeout-ms', '7000', '--json',
  ], {timeoutMs: 10000, allowNonZero: true}]]);
  assert.deepEqual(f.log.release, []);
});

test('收藏目录、中文、引号、& 与 % 原样传递，已核对的 replayed 回执可释放一次', () => {
  const title = '图片 "ABC" & %100%';
  const f = setup({title, parentId: '项目 A'});
  Object.assign(f.result, {replayed: true, dataRoot: '\\\\?\\' + config.dataRoot,
    executable: config.host.toUpperCase(), started: false, testProfile: false, favoriteImageVersion: 1});
  f.receipt.message = '成功 {"state":123}';
  f.capture.warningCode = 'worker_cleanup_failed';
  const out = f.run();
  assert.deepEqual(f.log.import[0][1].slice(6, 10), ['--parent-id', '项目 A', '--title', title]);
  assert.equal(out.warningCode, 'worker_cleanup_failed');
  assert.equal(out.replayed, true);
  assert.equal(out.release, 'confirmed');
  assert.deepEqual(f.log.release, [[requestId]]);
  assert.equal(f.log.import.length, 1);
});

test('参数限制分别按 UTF-8 字节与 Unicode 字符计算', () => {
  const f = setup({parentId: '🖼'.repeat(32), title: '💡'.repeat(200)});
  assert.equal(f.run().ok, true);
  for (const override of [
    {parentId: '🖼'.repeat(33)}, {parentId: ' '}, {parentId: '--help'}, {title: '💡'.repeat(201)},
    {title: '\ud800'}, {title: '新\n行'}, {title: '尾部 '}, {title: '--json'}, {title: ''},
    {dataRoot: 'C:foo'}, {dataRoot: '\\\\host\\share'}, {dataRoot: 'C:\\Data\\..\\foo'},
    {host: 'D:\\工具\\other.exe'}, {cli: 'D:\\OneDrive\\eaclip-cli.exe'},
    {cli: 'D:\\NUL\\eaclip-cli.exe'}, {cli: 'eaclip-cli.exe'}, {cli: 'D:\\eaclip-cli.exe --json'},
    {releaseOnConfirmed: 1}, {extra: true},
  ]) blocked(setup(override), 'invalid_input', 0, 0);
});

test('缺少宿主能力、非本地路径或目标不存在时不截图', () => {
  for (const mutate of [
    f => {f.ctx.process = {};}, f => {f.ctx.apiVersion = 2;},
    f => {delete f.ctx.desktop.releaseRaiShotResult;}, f => {f.operations.stat = fault;},
    f => {f.operations.stat = () => ({kind: 'missing'});}, f => {f.operations.stat = () => ({kind: 'file'});},
  ]) {
    const f = setup();
    mutate(f);
    blocked(f, 'unavailable', 0, 0);
  }
});

test('旧版、错目录、不可达或异常的 Clip 在截图前停止', () => {
  for (const change of [{processId: 0}, {favoriteImageVersion: undefined}, {dataRoot: 'D:\\错误'},
    {started: true}, {testProfile: true}, {executable: 'D:\\不匹配\\cliphost-app.exe'}]) {
    const f = setup();
    Object.assign(f.ready.result, change);
    blocked(f, 'unavailable', 0, 0);
  }
  const s = setup();
  s.operations.status = fault;
  blocked(s, 'unavailable', 0, 0);
});

test('只展示宿主明确拒绝时的已知原因，不泄漏异常正文或重试', () => {
  for (const code of ['raishot_unavailable', 'capture_result_unsupported', 'capture_result_busy',
    'capture_session_limit', 'capture_owned_file_unavailable', 'unknown_vendor_error']) {
    for (const effectState of ['not_started', 'unknown']) {
      const f = setup();
      f.operations.capture = () => { throw Object.assign(new Error('私密字段'), {code,effectState}); };
      blocked(f, effectState === 'not_started' && code !== 'unknown_vendor_error'
        ? code : 'capture_unconfirmed', 1, 0);
    }
  }
});

const userCancelled = {status:'cancelled', artifactVerified:false, imageEffectState:'not_started',
  errorCode:'user_cancelled', image:null, warningCode:null};

test('仅完整的主动取消回执可静默结束，矛盾回执不清理或收藏', () => {
  const valid = setup();
  Object.assign(valid.capture, userCancelled);
  blocked(valid, 'cancelled', 1, 0);
  const inherited = setup();
  inherited.operations.capture = () => {
    const reply = Object.assign(Object.create({warningCode:null}), inherited.capture, userCancelled, {extra:true});
    delete reply.warningCode;
    return reply;
  };
  blocked(inherited, 'capture_unconfirmed', 1, 0);
  for (const change of [
    {requestId:'wrong'}, {status:'failed'}, {imageEffectState:'unknown'}, {errorCode:'deadline_elapsed'},
    {artifactVerified:true}, {image:{}}, {warningCode:'worker_cleanup_failed'}, {automaticHistoryAdded:true},
    {automaticClipboardWritten:true}, {retryAllowed:true}, {completionScope:'clipboard'}, {unknown:true},
  ]) {
    const f = setup();
    Object.assign(f.capture, userCancelled, change);
    blocked(f, 'capture_unconfirmed', 1, 0);
    assert.deepEqual(f.log.release, []);
  }
});

test('取消、宿主异常、错误、未确认或可疑截图均不交给 CLI', () => {
  for (const status of ['cancelled', 'failed']) {
    const f = setup();
    Object.assign(f.capture, {status, artifactVerified: false, imageEffectState: 'unknown', errorCode: 'timeout', image: null});
    blocked(f, 'capture_unconfirmed', 1, 0);
  }
  const bad = setup();
  bad.operations.capture = fault;
  blocked(bad, 'capture_unconfirmed', 1, 0);
  for (const change of [
    {requestId: requestId.toUpperCase()}, {artifactVerified: false}, {imageEffectState: 'unknown'},
    {completionScope: 'clipboard'}, {image: null}, {errorCode: 'bad_result'}, {automaticClipboardWritten: true},
    {automaticHistoryAdded: true}, {sourceBusinessComplete: true}, {sourceAutoAdsorbVerified: true},
    {retryAllowed: true}, {retention: 'other'}, {warningCode: 'unexpected'},
  ]) {
    const f = setup();
    Object.assign(f.capture, change);
    blocked(f, 'capture_unconfirmed', 1, 0);
  }
});

test('PNG 必须属于同一请求，规范字节数与协议尺寸上限均生效', () => {
  for (const change of [
    {path: path.replace(requestId, favoriteId)}, {path: path.replace('运行 & 测试', 'OneDrive')},
    {path: '..\\image.png'}, {path: path + ':stream'}, {format: 'jpeg'}, {fileName: 'other.png'},
    {sha256: sha256.toUpperCase()}, {byteLength: 12345}, {byteLength: '012345'}, {byteLength: '67108865'},
    {byteLength: '32'},
    {height: 0}, {width: 65536}, {width: 8000, height: 4001}, {width: 1.2},
  ]) {
    const f = setup();
    Object.assign(f.image, change);
    blocked(f, 'capture_unconfirmed', 1, 0);
  }
});

test('32 MiB 可提交，超出 Clip 限制且在 RaiShot 范围内的 PNG 原地保留', () => {
  const f = setup();
  f.image.byteLength = '33554432';
  f.result.byteLength = 33554432;
  assert.equal(f.run().release, 'confirmed');
  for (const byteLength of ['33554433', '67108864']) {
    const oversized = setup();
    oversized.image.byteLength = byteLength;
    blocked(oversized, 'image_too_large', 1, 0);
  }
});

test('超时、非零退出、坏 JSON、重复或转义同名键及 accepted 都不重试或释放', () => {
  const f = setup();
  const ok = JSON.stringify(f.receipt);
  for (const invoke of [
    fault, () => ({code: 1, stdout: ok, stderr: ''}), () => ({code: 0, stdout: ok}),
    ...['', '{', ok + '{}', ok.replace('{', '{"state":"failed",'),
      ok.replace('"result":{', '"result":{"\\u0077idth":8,'),
      ok.replace('"confirmed"', '"accepted"'), ok.replace('"confirmed"', '"unknown"'),
      ok.replace('"ok":true', '"ok":false')].map(stdout => () => ({code: 0, stdout, stderr: '私密字段'})),
  ]) {
    const s = setup();
    s.operations.import = invoke;
    blocked(s, 'import_unconfirmed', 1, 1);
  }
});

test('目标被拒绝时保留原图，传输异常时保持未确认', () => {
  for (const state of ['failed', 'unknown']) {
    const f = setup();
    f.operations.import = () => ({code: 5, stderr: '', stdout: JSON.stringify({ok: false,
      state, submitted: true, error: {code: 'favorite_image_rejected', message: '私密字段'}})});
    blocked(f, state === 'failed' ? 'import_rejected' : 'import_unconfirmed', 1, 1);
  }
});

test('同路径宿主重启后，截图和选图只提交一次预检 PID，明确拒绝时保留文件', () => {
  for (const make of [setup, explorer]) {
    const f = make();
    const notices = [];
    f.ctx.ui = {...f.ctx.ui, notify: note => notices.push(note)};
    f.ready.result.processId = 4294967295;
    f.operations.import = () => ({code: 6, stderr: '', stdout: JSON.stringify({
      ok: false, state: 'failed', submitted: false, error: {code: 'host_changed', message: '私密字段'},
    })});
    const result = f.run();
    assert.deepEqual(result, {ok:false, state:'host_changed', submitted:false, requestId,
      release:'not_attempted', retryAllowed:false});
    assert.equal(f.log.status.length, 1);
    assert.equal(f.log.import.length, 1);
    const args = f.log.import[0][1];
    assert.equal(args.filter(value => value === '--expected-host-pid').length, 1);
    assert.equal(args[args.indexOf('--expected-host-pid') + 1], '4294967295');
    assert.deepEqual(f.log.release, []);
    assert.equal(notices.length, 1);
    assert.equal(notices[0].level, 'warning');
    assert.match(notices[0].message, /未提交|没有提交/);
    assert.doesNotMatch(JSON.stringify(notices), /4294967295|私密字段|\.png|\.exe/i);
  }
});

test('截图快捷键按实际收藏结果提示，取消时安静，清理失败不提示重复收藏', () => {
  for (const [change, state, level, message] of [
    [f => Object.assign(f.capture, userCancelled), 'cancelled', null, null],
    [f => { f.capture.status = 'cancelled'; }, 'capture_unconfirmed', 'warning', /未提交|没有提交/],
    [f => { f.operations.status = fault; }, 'unavailable', 'warning', /检查截图收藏/],
    [f => { f.operations.capture = fault; }, 'capture_unconfirmed', 'warning', /未提交|没有提交/],
    [f => { f.operations.import = fault; }, 'import_unconfirmed', 'warning', /查看 Clip 收藏/],
    [f => { f.operations.release = fault; }, 'confirmed', 'warning', /已保存.*临时/],
    [() => {}, 'confirmed', 'success', /已保存/],
  ]) {
    const f = setup();
    const notes = [];
    f.ctx.ui = {notify: note => { notes.push(note); throw new Error('通知不可用'); }};
    change(f);
    const result = f.run();
    assert.equal(result.state, state);
    assert.equal(notes.length, level ? 1 : 0);
    if (level) {
      assert.equal(notes[0].level, level);
      assert.match(notes[0].message, message);
      assert.doesNotMatch(JSON.stringify(notes), /私密字段|\.exe|\.png|[a-f0-9]{32}/i);
    }
    assert.ok(f.log.capture.length <= 1 && f.log.import.length <= 1 && f.log.release.length <= 1);
  }
});

test('实例变化的退出码或未提交证据不一致时，不宣称未写入', () => {
  for (const [code, change] of [[6, {submitted:true}], [6, {submitted:undefined}],
    [6, {state:'unknown'}], [6, {ok:true}], [6, {error:{code:'incompatible_protocol'}}], [5, {}]]) {
    const f = setup();
    f.operations.import = () => ({code, stderr:'', stdout:JSON.stringify({
      ok:false, state:'failed', submitted:false, error:{code:'host_changed'}, ...change,
    })});
    blocked(f, 'import_unconfirmed', 1, 1);
  }
});

test('没有程序路径、资料目录或能力声明时不能释放', () => {
  for (const key of ['started', 'testProfile', 'executable', 'dataRoot', 'favoriteImageVersion']) {
    const f = setup();
    delete f.result[key];
    blocked(f, 'import_unconfirmed', 1, 1);
  }
});

test('即使退出成功，错配请求、摘要、文件、目录、实例或回执类型也不能释放', () => {
  for (const change of [
    {schemaVersion: '1'}, {scope: 'accepted'}, {requestId: favoriteId}, {favoriteId: 'abc'},
    {sha256: '0'.repeat(64)}, {width: 90}, {height: 160}, {byteLength: '12345'}, {byteLength: 12344},
    {parentId: ''}, {parentId: undefined}, {replayed: 0}, {started: true}, {processId: 722},
    {executable: 'C:\\其他\\cliphost-app.exe'}, {dataRoot: 'C:\\其他'}, {testProfile: true}, {favoriteImageVersion: 2},
  ]) {
    const f = setup();
    Object.assign(f.result, change);
    blocked(f, 'import_unconfirmed', 1, 1);
  }
});

test('释放超时或错配单列未知，保留已确认收藏，不发起第二次写入或清理', () => {
  for (const change of [null, {scope: 'all'}, {requestId: favoriteId}, {released: false}, {sessionDirectoryRetained: false}]) {
    const f = setup();
    if (change === null) f.operations.release = fault;
    else Object.assign(f.release, change);
    const out = f.run();
    assert.equal(out.state, 'confirmed');
    assert.equal(out.favoriteId, favoriteId);
    assert.equal(out.release, 'unknown');
    assert.equal(out.retryAllowed, false);
    assert.equal(f.log.import.length, 1);
    assert.deepEqual(f.log.release, [[requestId]]);
  }
});

test('独立测试模式只认测试宿主与非采集回执，正式和测试参数不得交叉', () => {
  const host = 'D:\\测试\\cliphost_core-0123456789abcdef.exe';
  const fixture = () => {
    const f = setup({host});
    Object.assign(f.result, {testProfile: true, captureEnabled: false, started: false,
      executable: host, dataRoot: config.dataRoot, favoriteImageVersion: 1});
    return f;
  };
  const invoke = f => runFavoriteImage(f.ctx, f.settings, 'script-test');
  const good = fixture();
  assert.equal(invoke(good).release, 'confirmed');
  const args = good.log.import[0][1];
  assert.ok(args.includes('--test-data-root'));
  assert.ok(!args.includes('--expected-data-root'));
  assert.equal(args[args.indexOf('--expected-host-pid') + 1], '721');
  const normal = setup();
  assert.equal(invoke(normal).state, 'invalid_input');
  assert.equal(normal.log.capture.length, 0);
  blocked(fixture(), 'invalid_input', 0, 0);
  for (const change of [
    {testProfile: false}, {testProfile: undefined}, {captureEnabled: true}, {captureEnabled: undefined},
    {started: true}, {executable: config.host}, {dataRoot: 'D:\\其他'}, {favoriteImageVersion: undefined},
  ]) {
    const f = fixture();
    Object.assign(f.result, change);
    assert.equal(invoke(f).state, 'import_unconfirmed');
    assert.equal(f.log.import.length, 1);
    assert.deepEqual(f.log.release, []);
  }
});
