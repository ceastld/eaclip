// OmniTrigger Script 动作。只在可信动作包中编辑这里，不接受绑定输入覆盖。
const SETTINGS = {
  checkEnabled: false, // 允许检查。即使已有截图快捷键，也可以单独开启。
  enabled: false,
  selectionEnabled: false,
  releaseOnConfirmed: false,
  cli: '',
  host: '',
  dataRoot: '',
  parentId: null,
  title: null,
};

export function main(ctx) {
  return runFavoriteImage(ctx, SETTINGS);
}

const HEX32 = /^[0-9a-f]{32}$/;
const HEX64 = /^[0-9a-f]{64}$/;
const record = v => v !== null && typeof v === 'object' && !Array.isArray(v);
const id = v => typeof v === 'string' && HEX32.test(v);

function clean(s) {
  if (typeof s !== 'string' || !s || s !== s.trim() || /[\x00-\x1f\x7f-\x9f]/.test(s)) return false;
  for (const ch of s) {
    const point = ch.codePointAt(0);
    if (point >= 0xd800 && point <= 0xdfff) return false;
  }
  return true;
}

// 仅作词法初筛。固定本地盘、链接和占位属性还须由 ctx.fs.stat 与实际读取方复核。
function local(path, leaf) {
  if (!clean(path) || path.length > 32767 || !/^[A-Za-z]:\\/.test(path)) return false;
  const parts = path.slice(3).split('\\');
  return parts.every(p => p && !/[. ]$|[<>:"/|?*]/.test(p) &&
    !/^(?:OneDrive.*|Dropbox|iCloud.*|Google Drive.*)$/i.test(p) &&
    !/^(?:con|conin\$|conout\$|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³]) *(?:\.|$)/i.test(p)) &&
    (!leaf || leaf.test(parts[parts.length - 1]));
}

function label(s, parent) {
  if (s === null) return true;
  if (!clean(s) || s.startsWith('--')) return false;
  let size = 0;
  for (const ch of s) {
    const n = ch.codePointAt(0);
    size += !parent || n < 128 ? 1 : n < 2048 ? 2 : n < 65536 ? 3 : 4;
  }
  return size <= (parent ? 128 : 200);
}

function configured(s, test) {
  const host = test ? /^cliphost_core-[a-f0-9]{8,64}\.exe$/i : /^cliphost-(app|gpui)\.exe$/i;
  return Object.keys(s).every(k => Object.prototype.hasOwnProperty.call(SETTINGS, k)) &&
    typeof s.releaseOnConfirmed === 'boolean' &&
    local(s.cli, /^eaclip-cli\.exe$/i) && local(s.host, host) &&
    local(s.dataRoot) && label(s.parentId, true) && label(s.title, false);
}

function fileResult(r) {
  return record(r) && id(r.requestId) && r.completionScope === 'png_file_only' &&
    r.automaticClipboardWritten === false && r.automaticHistoryAdded === false &&
    r.sourceBusinessComplete === false && r.sourceAutoAdsorbVerified === false &&
    r.retryAllowed === false && r.retention === 'caller_owned_until_explicit_release';
}

// 迟到的超时也可能带 cancelled，甚至已经写出图片。只对明确的用户取消保持静默。
function userCancelled(r) {
  const fields = ['requestId', 'status', 'completionScope', 'image', 'errorCode', 'imageEffectState',
    'artifactVerified', 'automaticClipboardWritten', 'automaticHistoryAdded', 'sourceBusinessComplete',
    'sourceAutoAdsorbVerified', 'retention', 'warningCode', 'retryAllowed'];
  return record(r) && Reflect.ownKeys(r).length === fields.length &&
    fields.every(key => Object.prototype.hasOwnProperty.call(r, key)) && fileResult(r) &&
    r.status === 'cancelled' && r.errorCode === 'user_cancelled' && r.image === null &&
    r.imageEffectState === 'not_started' && r.artifactVerified === false && r.warningCode === null;
}

function verified(r) {
  if (!fileResult(r) || r.status !== 'completed' || r.errorCode !== null ||
      r.imageEffectState !== 'confirmed' || r.artifactVerified !== true ||
      !(r.warningCode === null || r.warningCode === 'worker_cleanup_failed')) return false;
  const i = r.image;
  return record(i) && i.fileName === 'image.png' && i.format === 'png' &&
    local(i.path) && i.path.endsWith('\\raishot-results\\capture-' + r.requestId + '\\image.png') &&
    typeof i.sha256 === 'string' && HEX64.test(i.sha256) &&
    typeof i.byteLength === 'string' && /^[1-9][0-9]{0,7}$/.test(i.byteLength) &&
    Number(i.byteLength) >= 33 && Number(i.byteLength) <= 67108864 &&
    [i.width, i.height].every(n => Number.isInteger(n) && n > 0 && n <= 65535) &&
    i.width * i.height <= 32000000;
}

function argumentsFor(s, r, test, pid, lookup) {
  const args = lookup ? ['favorite-image-status'] : ['favorite-image', r.image.path];
  args.push('--request-id', r.requestId, '--sha256', r.image.sha256);
  if (s.parentId !== null) args.push('--parent-id', s.parentId);
  if (s.title !== null) args.push('--title', s.title);
  args.push(test ? '--test-data-root' : '--expected-data-root', s.dataRoot, '--host', s.host,
    '--expected-host-pid', String(pid), '--no-start', '--timeout-ms', lookup ? '1800' : '7000', '--json');
  return args;
}

// JSON.parse 校验整个文档。逐对象检查解码后的成员名，避免重复键最后一项覆盖前值。
function readReceipt(raw) {
  const value = JSON.parse(raw);
  const stack = [];
  const tokens = /[{}]|"(?:[^"\\]|\\.)*"\s*:?/g;
  let match;
  while ((match = tokens.exec(raw))) {
    const token = match[0];
    if (token === '{') stack.push(new Set());
    else if (token === '}') stack.pop();
    else if (token.endsWith(':')) {
      const keys = stack[stack.length - 1];
      const key = JSON.parse(token.slice(0, -1));
      if (keys.has(key)) return null;
      keys.add(key);
    }
  }
  return value;
}

function samePath(actual, configuredPath) {
  if (typeof actual !== 'string') return false;
  if (actual.startsWith('\\\\?\\')) actual = actual.slice(4);
  return actual.toLowerCase() === configuredPath.toLowerCase();
}

function sameInstance(f, s, test) {
  return record(f) && Number.isInteger(f.processId) && f.processId > 0 && f.processId <= 4294967295 &&
    f.started === false && f.testProfile === test && (!test || f.captureEnabled === false) &&
    samePath(f.executable, s.host) && samePath(f.dataRoot, s.dataRoot);
}

const step = (state, advice) => ({state, advice});

// 三个入口共用只读握手。导入前将预检的进程号交给 CLI，成功后再次核对回执。
function preflight(ctx, s, test) {
  if (ctx.apiVersion !== 1 || typeof ctx.fs?.stat !== 'function' || typeof ctx.process?.capture !== 'function') {
    return step('sdk_unavailable', '请使用支持文件状态和进程采集的 OmniTrigger Script 宿主。');
  }
  for (const [path, kind, state, advice] of [
    [s.cli, 'file', 'cli_unavailable', '请核对本机 Clip 命令行工具的位置。'],
    [s.host, 'file', 'host_unavailable', '请核对本机 Clip 宿主程序的位置。'],
    [s.dataRoot, 'directory', 'root_unavailable', '请核对本机 Clip 数据目录。'],
  ]) {
    try {
      if (ctx.fs.stat(path)?.kind !== kind) return step(state, advice);
    } catch {
      return step(state, advice);
    }
  }
  const failed = step('status_failed', '无法核实 Clip 状态，请检查程序版本、运行实例和数据目录。');
  try {
    const p = ctx.process.capture(s.cli, ['status', test ? '--test-data-root' : '--expected-data-root',
      s.dataRoot, '--host', s.host, '--no-start', '--timeout-ms', '1500', '--json'],
      {timeoutMs: 2500, allowNonZero: true});
    if (!record(p) || typeof p.stdout !== 'string' || typeof p.stderr !== 'string') return failed;
    const r = readReceipt(p.stdout);
    if (!record(r)) return failed;
    if (p.code !== 0) {
      if (r.ok !== false || r.state !== 'failed' || r.submitted !== false) return failed;
      if (p.code === 3 && r.error?.code === 'not_running') return step('not_running', '请先手动启动 Clip。');
      if (p.code === 4 && r.error?.code === 'timeout') return step('timeout', 'Clip 响应超时，请检查运行实例。');
      if (p.code === 6 && r.error?.code === 'incompatible_protocol') {
        return step('incompatible_protocol', '请使用协议匹配的 Clip 命令行工具和宿主。');
      }
      return failed;
    }
    if (r.ok !== true || r.state !== 'ready' || !record(r.result)) return failed;
    if (!sameInstance(r.result, s, test)) return step('host_mismatch', '未匹配到指定 Clip 实例，请核对宿主和数据目录。');
    if (r.result.favoriteImageVersion !== 1) {
      return step('favorite_image_unsupported', '请更新 Clip 命令行工具和宿主，确认两者支持图片收藏。');
    }
    if (r.result.expectedHostPidSupported !== true) {
      return step('favorite_image_unsupported', '请更新 Clip 命令行工具，以便在保存前核对宿主进程。');
    }
    const canLookup = r.result.favoriteImageStatusVersion === 1;
    const advice = canLookup
      ? 'Clip 已就绪。收藏回执传输中断时，动作会自动核对一次。'
      : 'Clip 可保存图片。当前版本不支持只读核对，传输中断后请手动查看收藏。';
    return {state: 'ready', advice, pid: r.result.processId, canLookup};
  } catch {
    return failed;
  }
}

function matchesFavorite(f, s, source, test, pid) {
  const i = source.image;
  return record(f) && f.schemaVersion === 1 && f.requestId === source.requestId &&
    id(f.favoriteId) && f.sha256 === i.sha256 && f.byteLength === Number(i.byteLength) &&
    f.width === i.width && f.height === i.height && f.parentId === s.parentId &&
    f.processId === pid && f.favoriteImageVersion === 1 && sameInstance(f, s, test);
}

function stop(state, requestId = null) {
  return {ok: false, state, requestId, release: 'not_attempted', retryAllowed: false};
}

const capabilities = {
  protocolVersion: 1, imageTransport: 'owned_png_file', maxPngBytes: 67108864,
  maxPixels: 32000000, maxLifetimeMs: 30000,
};

function checkRaiShot(ctx, settings) {
  if (ctx.apiVersion !== 1 || typeof ctx.desktop?.checkRaiShotResult !== 'function') {
    return step('unverified', '当前 Script 宿主没有可用的只读检查接口，尚未核实 RaiShot 文件结果能力。');
  }
  if (typeof ctx.desktop.captureRaiShotResult !== 'function' ||
      (settings.releaseOnConfirmed && typeof ctx.desktop.releaseRaiShotResult !== 'function')) {
    return step('sdk_unavailable', '请更新 OmniTrigger 的 Script 宿主，确认支持所需的截图和释放接口。');
  }
  try {
    const result = ctx.desktop.checkRaiShotResult();
    const fields = Object.keys(capabilities);
    if (!record(result) || Reflect.ownKeys(result).length !== fields.length ||
        !fields.every(key => Object.getOwnPropertyDescriptor(result, key)?.value === capabilities[key])) {
      return step('invalid_response', '文件结果协议不匹配，请核对 RaiShot 与 OmniTrigger 的兼容版本。');
    }
    return step('ready', 'RaiShot 已声明支持截图文件结果，未执行截图。');
  } catch (error) {
    if (error?.effectState === 'not_started') {
      switch (error.code) {
        case 'raishot_unavailable':
          return step('raishot_unavailable', '请启用 RaiShot 插件，核对所选完整安装包和版本。');
        case 'capture_result_unsupported':
          return step('capture_result_unsupported', '请使用与 OmniTrigger 兼容且支持文件结果的 RaiShot。');
        case 'capture_result_busy':
          return step('capture_result_busy', '截图会话仍在处理，请先确认上一次截图的结果。');
        case 'capture_session_limit':
          return step('capture_session_limit', '已达到截图会话上限，请先核对并处理保留的图片。');
        case 'capture_owned_file_unavailable':
          return step('capture_owned_file_unavailable', '请核对本地插件程序和截图结果目录，避开链接、占位文件和同名文件。');
        case 'cancelled':
          return step('cancelled', '已取消检查，没有开始截图。');
        case 'unsupported_platform':
          return step('unsupported_platform', '文件截图需要 Windows 上支持此功能的 OmniTrigger 宿主。');
        case 'native_bridge_unavailable':
          return step('native_bridge_unavailable', '请在支持本机接口的 OmniTrigger 应用内检查。');
        case 'timeout':
          return step('timeout', 'RaiShot 能力检查超时，请核对本机安装。');
      }
    }
    return step('probe_failed', '无法核实 RaiShot 文件结果能力，请检查插件和 Script 宿主。');
  }
}

// 只做状态查询和能力探测。两个环节独立报告，旧宿主上不以真实截图代替检查。
export function runFavoriteCheck(ctx, settings = SETTINGS, profile = 'normal') {
  const skip = (state, advice) => ({ok: false, state,
    clip: step('not_checked', advice), raishot: step('not_checked', advice)});
  if (!record(settings) || settings.checkEnabled !== true) {
    return skip('disabled', '请填写动作包配置并打开 checkEnabled，截图开关可保持关闭。');
  }
  const test = profile === 'script-test';
  if ((!test && profile !== 'normal') || !configured(settings, test) ||
      !record(ctx?.input) || Reflect.ownKeys(ctx.input).length) {
    return skip('invalid_input', '请核对动作包内的本机配置，并将绑定输入保持为空对象。');
  }
  const clip = preflight(ctx, settings, test);
  const raishot = checkRaiShot(ctx, settings);
  const ok = clip.state === 'ready' && raishot.state === 'ready';
  const unverified = clip.state === 'ready' && raishot.state === 'unverified';
  return {ok, state: ok ? 'ready' : unverified ? 'unverified' : 'blocked',
    clip: step(clip.state, clip.advice), raishot};
}

// 此导出仅供可信包内复用及离线测试。动作入口使用上方固定配置。
export function runFavoriteImage(ctx, settings, profile = 'normal') {
  const result = captureAndSave(ctx, settings, profile);
  switch (result.state) {
    case 'disabled':
    case 'invalid_input':
    case 'cancelled':
      return result;
    case 'unavailable':
      return notice(ctx, result, '尚未开始截图，请先运行「检查截图收藏」。');
    case 'raishot_unavailable':
    case 'capture_result_unsupported':
      return notice(ctx, result, '截图工具不可用，请检查 RaiShot 插件和版本。');
    case 'capture_result_busy':
      return notice(ctx, result, '另一次截图仍在进行，本次没有提交收藏。');
    case 'capture_session_limit':
    case 'capture_owned_file_unavailable':
      return notice(ctx, result, '暂时无法创建截图文件，请检查临时目录和保留的会话。');
    case 'capture_unconfirmed':
      return notice(ctx, result, '未能确认截图文件，本次没有提交收藏。');
    case 'image_too_large':
      return notice(ctx, result, '截图超过 32 MiB，已保留原图，没有提交收藏。');
    default:
      return importNotice(ctx, result);
  }
}

function captureAndSave(ctx, settings, profile) {
  if (!record(settings) || settings.enabled !== true) return stop('disabled');
  const test = profile === 'script-test';
  if ((!test && profile !== 'normal') || !configured(settings, test) ||
      !record(ctx.input) || Object.keys(ctx.input).length) return stop('invalid_input');
  let clip;
  try {
    if (typeof ctx.desktop.captureRaiShotResult !== 'function' ||
        (settings.releaseOnConfirmed && typeof ctx.desktop.releaseRaiShotResult !== 'function')) {
      return stop('unavailable');
    }
    clip = preflight(ctx, settings, test);
    if (clip.state !== 'ready') return stop('unavailable');
  } catch {
    return stop('unavailable');
  }

  let capture;
  try {
    capture = ctx.desktop.captureRaiShotResult({timeoutMs: 30000});
  } catch (error) {
    // 仅在原生宿主确认没有开始截图时展示明确原因。不要回传异常正文或路径。
    if (error?.effectState === 'not_started' &&
        ['raishot_unavailable', 'capture_result_unsupported', 'capture_result_busy',
          'capture_session_limit', 'capture_owned_file_unavailable'].includes(error.code)) {
      return stop(error.code);
    }
    return stop('capture_unconfirmed');
  }
  const requestId = record(capture) && id(capture.requestId) ? capture.requestId : null;
  if (!verified(capture)) {
    return stop(userCancelled(capture) ? 'cancelled' : 'capture_unconfirmed', requestId);
  }
  // OmniTrigger 的 64 MiB 文件回执可能超出 Clip 接口的 32 MiB 读取上限。
  if (Number(capture.image.byteLength) > 32 * 1024 * 1024) return stop('image_too_large', requestId);

  const result = submitImage(ctx, settings, capture, test, clip);
  if (!result.ok || result.verifiedByLookup) return result;
  result.warningCode = capture.warningCode;
  if (!settings.releaseOnConfirmed) return result;
  result.release = 'unknown';
  try {
    const reply = ctx.desktop.releaseRaiShotResult(requestId);
    if (record(reply) && reply.released === true && reply.requestId === requestId &&
        reply.scope === 'owned_png_file' && reply.sessionDirectoryRetained === true) result.release = 'confirmed';
  } catch {
    // 收藏已经确认。清理结果不明时保留首次回执，不补发。
  }
  return result;
}

// 核对已提交的请求。查询不传图片路径，查不到或查询本身失败都不再发起操作。
function lookupImage(ctx, settings, source, test, clip) {
  const {requestId} = source;
  const unknown = stop('import_unconfirmed', requestId);
  if (!clip.canLookup) return unknown;
  try {
    const p = ctx.process.capture(settings.cli, argumentsFor(settings, source, test, clip.pid, true),
      {timeoutMs: 2800, allowNonZero: true});
    if (p?.code !== 0 || typeof p.stdout !== 'string' || typeof p.stderr !== 'string') return unknown;
    const r = readReceipt(p.stdout);
    if (!record(r) || r.ok !== true || r.state !== 'checked' || r.submitted !== false || 'error' in r) return unknown;
    const f = r.result;
    if (!matchesFavorite(f, settings, source, test, clip.pid) || f.favoriteImageStatusVersion !== 1 ||
        f.scope !== 'favorite_png_status' || f.status !== 'verified' || 'replayed' in f) return unknown;
    return {ok:true, state:'confirmed', requestId, favoriteId:f.favoriteId, verifiedByLookup:true,
      retryAllowed:false, release:'not_attempted'};
  } catch {
    return unknown;
  }
}

// 写入只调用一次。仅传输中断允许核对，不能用查询覆盖已收到的拒绝或矛盾回执。
function submitImage(ctx, settings, source, test, clip) {
  const {requestId} = source;
  const unknown = stop('import_unconfirmed', requestId);
  let p;
  try {
    p = ctx.process.capture(settings.cli, argumentsFor(settings, source, test, clip.pid, false),
      {timeoutMs: 10000, allowNonZero: true});
  } catch (e) {
    if (e?.method === 'process.capture' && e.effectState === 'unknown' &&
        ['process_timeout', 'process_read_failed', 'timeout', 'native_bridge_failed',
          'desktop_connection', 'desktop_timeout'].includes(e.code)) {
      return lookupImage(ctx, settings, source, test, clip);
    }
    return unknown;
  }
  if (!record(p) || typeof p.stdout !== 'string' || typeof p.stderr !== 'string') return unknown;
  let r;
  try { r = readReceipt(p.stdout); } catch { return unknown; }
  if (!record(r)) return unknown;
  if (p.code === 0 && r.ok === true && r.state === 'confirmed' && !('error' in r) &&
      (!('submitted' in r) || r.submitted === true)) {
    const f = r.result;
    if (!matchesFavorite(f, settings, source, test, clip.pid) ||
        f.scope !== 'favorite_png_verified' || typeof f.replayed !== 'boolean') return unknown;
    return {ok: true, state: 'confirmed', requestId, favoriteId: f.favoriteId,
      replayed: f.replayed, retryAllowed: false, release: 'not_requested'};
  }
  if (r.ok !== false || !record(r.error) || 'result' in r) return unknown;
  if (r.state === 'unknown' && r.submitted === true &&
      ((p.code === 4 && r.error.code === 'timeout') || (p.code === 6 && r.error.code === 'transport_error'))) {
    return lookupImage(ctx, settings, source, test, clip);
  }
  if (r.state !== 'failed') return unknown;
  if (p.code === 6 && r.submitted === false && r.error.code === 'host_changed') {
    return {...stop('host_changed', requestId), submitted: false};
  }
  if (p.code === 5 && r.submitted === true && r.error.code === 'favorite_image_rejected') {
    return stop('import_rejected', requestId);
  }
  if (p.code === 2 && r.submitted === false && r.error.code === 'invalid_image') {
    return stop('image_unavailable', requestId);
  }
  return unknown;
}

// 只从本次资源管理器目标取单选，不模拟复制，也不拿当前目录补全路径。
function selectedPng(ctx) {
  const {currentDirectory, selectedPaths} = ctx.desktop.explorerContext();
  if (!Array.isArray(selectedPaths) || selectedPaths.length !== 1 ||
      !(currentDirectory === null || typeof currentDirectory === 'string')) return null;
  const path = selectedPaths[0];
  if (!local(path, /^.+\.png$/i) || /[\u2028\u2029\u202a-\u202e\u2066-\u2069]/.test(path)) return null;
  const name = path.slice(path.lastIndexOf('\\') + 1);
  if (name.length > 255 || ctx.fs.stat(path)?.kind !== 'file') return null;
  return {currentDirectory, path, name};
}

function inspectPng(ctx, settings, path) {
  const p = ctx.process.capture(settings.cli, ['--json', 'inspect-image', path],
    {timeoutMs: 5000, allowNonZero: true});
  if (p?.code !== 0 || typeof p.stdout !== 'string' || typeof p.stderr !== 'string') return null;
  const r = readReceipt(p.stdout);
  const f = r?.result;
  if (r?.ok !== true || r.state !== 'inspected' || r.submitted !== false || !record(f) ||
      f.scope !== 'local_png' || f.schemaVersion !== 1 || !id(f.requestId) ||
      typeof f.sha256 !== 'string' || !HEX64.test(f.sha256) ||
      !Number.isInteger(f.byteLength) || f.byteLength < 57 || f.byteLength > 32 * 1024 * 1024 ||
      ![f.width, f.height].every(n => Number.isInteger(n) && n > 0 && n <= 65535) ||
      f.width * f.height > 32000000) return null;
  const {requestId, sha256, byteLength, width, height} = f;
  return {requestId, image: {path, sha256, byteLength, width, height}};
}

function notice(ctx, result, message) {
  try {
    const level = result.ok && result.release !== 'unknown' ? 'success' : 'warning';
    ctx.ui.notify({title: 'Clip 图片收藏', message, level});
  } catch {
    // 通知不可用时仍返回原始业务状态。
  }
  return result;
}

function importNotice(ctx, result) {
  const message = result.verifiedByLookup ? '经核对，图片已保存到 Clip 收藏，原图已保留。'
    : result.ok && result.release === 'unknown' ? '收藏已保存，临时图片清理结果未确认。请勿重复收藏。'
    : result.ok ? '图片副本已保存到 Clip 收藏。'
    : result.state === 'host_changed' ? 'Clip 进程已变更，本次没有提交收藏。'
    : result.state === 'image_unavailable' ? '图片已变更或无法读取，本次没有提交收藏。'
    : result.state === 'import_rejected' ? 'Clip 未接收这张图片，请检查图片内容和收藏目录。'
    : '未收到完整回执，请先查看 Clip 收藏，避免重复保存。';
  return notice(ctx, result, message);
}

export function runSelectedImage(ctx, settings = SETTINGS, profile = 'normal') {
  if (!record(settings) || settings.selectionEnabled !== true) return stop('disabled');
  const test = profile === 'script-test';
  if ((!test && profile !== 'normal') || !configured(settings, test) ||
      !record(ctx?.input) || Reflect.ownKeys(ctx.input).length) return stop('invalid_input');
  const fail = (state, message) => notice(ctx, stop(state), message);
  if (ctx.apiVersion !== 1 || typeof ctx.desktop?.explorerContext !== 'function' ||
      typeof ctx.fs?.stat !== 'function' || typeof ctx.ui?.choose !== 'function') {
    return fail('sdk_unavailable', '请使用支持资源管理器选区和确认窗口的 OmniTrigger。');
  }
  let selected;
  try { selected = selectedPng(ctx); } catch { /* 目标已变或文件不可用。 */ }
  if (!selected) return fail('invalid_selection', '请在资源管理器中选择一张本地 PNG 图片。');
  const clip = preflight(ctx, settings, test);
  if (clip.state !== 'ready') return fail(clip.state, clip.advice);
  let source;
  try { source = inspectPng(ctx, settings, selected.path); } catch { /* 不传递原始错误和路径。 */ }
  if (!source) return fail('inspection_failed', '请检查图片是否为 32 MiB 以内的静态 PNG，以及 Clip 命令行是否支持 inspect-image。');
  const {width, height, byteLength} = source.image;
  try {
    const choice = ctx.ui.choose({title: '将选中的 PNG 收藏到 Clip？', items: [
      {id: 'cancel', label: '取消'},
      {id: 'save', label: '保存图片副本',
        description: selected.name + ' · ' + width + ' × ' + height + ' · ' + Math.ceil(byteLength / 1024) + ' KiB'},
    ]});
    if (!record(choice) || Reflect.ownKeys(choice).length !== 2 ||
        Object.getOwnPropertyDescriptor(choice, 'status')?.value !== 'selected' ||
        Object.getOwnPropertyDescriptor(choice, 'id')?.value !== 'save') return stop('cancelled');
  } catch { return fail('confirmation_failed', '未能确认，本次没有提交收藏。'); }
  let current;
  try { current = selectedPng(ctx); } catch { /* 不能在失去原目标后继续。 */ }
  if (!current || current.path !== selected.path || current.currentDirectory !== selected.currentDirectory) {
    return fail('selection_changed', '选区或目标窗口已变化，本次没有提交收藏。');
  }
  // 导入时 CLI 对重新打开的字节核对最初的 SHA-256。永远不释放用户的原图。
  return importNotice(ctx, submitImage(ctx, settings, source, test, clip));
}
