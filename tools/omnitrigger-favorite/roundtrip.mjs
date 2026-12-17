// 只供 Rust 的 favorite_image_node_adapter_roundtrip 隔离测试调用。
// 用合成选区与确认操作驱动真实 CLI，宿主另行校验收藏和历史记录。
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {lstatSync, mkdtempSync, readFileSync, rmdirSync, unlinkSync, writeFileSync} from 'node:fs';
import {basename, dirname, join, relative, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {crc32, deflateSync} from 'node:zlib';
import {runSelectedImage} from '../../examples/omnitrigger-favorite/main.mjs';

function u32(n) {
  const bytes = Buffer.alloc(4);
  bytes.writeUInt32BE(n);
  return bytes;
}
function chunk(type, data = Buffer.alloc(0)) {
  const body = Buffer.concat([Buffer.from(type), data]);
  return Buffer.concat([u32(data.length), body, u32(crc32(body))]);
}
function pixel(red) {
  return Buffer.concat([Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk('IHDR', Buffer.from('00000001000000010806000000', 'hex')),
    chunk('IDAT', deflateSync(Buffer.from([0, red, 34, 56, 90]))), chunk('IEND')]);
}

assert.equal(process.platform, 'win32');
const cli = resolve(process.env.EACLIP_TEST_CLI);
const host = resolve(process.env.EACLIP_TEST_HOST);
const dataRoot = resolve(process.env.EACLIP_TEST_ROOT);
assert.equal(basename(cli), 'eaclip-cli.exe');
assert.match(basename(host), /^cliphost_core-[a-f0-9]{8,64}\.exe$/);
const tmp = fileURLToPath(new URL('../../.tmp/', import.meta.url));
assert.match(relative(tmp, dataRoot), /^favorite-png-[\w-]+\\profile$/);
for (const path of [tmp, dirname(dataRoot), dataRoot]) {
  assert.ok(lstatSync(path).isDirectory());
}
const work = mkdtempSync(join(dirname(dataRoot), 'selected-'));
const path = join(work, '--样本 📌 & 50%.PNG');
const settings = {cli, host, dataRoot, selectionEnabled:true, enabled:false,
  releaseOnConfirmed:true, parentId:null, title:null};
const original = pixel(9);
const sha256 = createHash('sha256').update(original).digest('hex');
writeFileSync(path, original, {flag:'wx'});
let replace = false;
let stale = true;
let expectedPid;
let committed;
let lookups = 0;
let sent = [];
function execute(program, args, options) {
  assert.equal(program, cli);
  if (['favorite-image', 'favorite-image-status', 'status'].includes(args[0])) {
    assert.ok(args.includes('--no-start') && args.includes('--test-data-root'));
    assert.equal(args[args.indexOf('--test-data-root') + 1], dataRoot);
    assert.equal(args[args.indexOf('--host') + 1], host);
  } else assert.deepEqual(args, ['--json','inspect-image',path]);
  if (args[0] === 'favorite-image') {
    assert.equal(args[1], path);
    assert.equal(args[args.indexOf('--sha256') + 1], sha256);
    assert.equal(args[args.indexOf('--expected-host-pid') + 1], String(expectedPid));
    sent.push(args);
  }
  if (args[0] === 'favorite-image-status') {
    lookups++;
    assert.equal(lookups, 1);
    assert.equal(args.includes(path), false);
    assert.equal(args[args.indexOf('--request-id') + 1], committed.requestId);
    assert.equal(args[args.indexOf('--sha256') + 1], sha256);
    assert.equal(args[args.indexOf('--expected-host-pid') + 1], String(expectedPid));
  }
  const {status,stdout,stderr,error} = spawnSync(program,args,{
    timeout:options.timeoutMs, shell:false, windowsHide:true, encoding:'utf8',
  });
  if (error) throw error;
  if (args[0] === 'status') {
    const statusReply = JSON.parse(stdout);
    assert.equal(statusReply.result.expectedHostPidSupported, true);
    assert.equal(statusReply.result.favoriteImageStatusVersion, 1);
    assert.notEqual(statusReply.result.processId, process.pid);
    // 模拟用户确认图片后同路径的宿主已重启。只替换预检时记下的 PID，
    // 实际管道身份检查及图片提交仍由真实 CLI 完成。
    if (stale) statusReply.result.processId = process.pid;
    expectedPid = statusReply.result.processId;
    return {code:status, stdout:JSON.stringify(statusReply), stderr};
  }
  // 真正保存一次，在调用方丢弃成功回执。恢复只能走真实的只读查询。
  if (args[0] === 'favorite-image' && status === 0 && !committed) {
    committed = JSON.parse(stdout).result;
    return {code:4, stdout:JSON.stringify({ok:false, state:'unknown', submitted:true,
      error:{code:'timeout'}}), stderr:''};
  }
  return {code:status,stdout,stderr};
}
const ctx = {
  apiVersion:1, input:{},
  desktop:{explorerContext:() => ({currentDirectory:work, selectedPaths:[path]})},
  fs:{stat(p) {
    assert.ok([path,cli,host,dataRoot].includes(p));
    const stat = lstatSync(p);
    return {kind:stat.isDirectory() ? 'directory' : stat.isFile() ? 'file' : 'other'};
  }},
  process:{capture:execute},
  ui:{choose() {
    if (replace) writeFileSync(path,pixel(17));
    return {status:'selected',id:'save'};
  }, notify:() => ({submitted:true})},
};

const changed = runSelectedImage(ctx,settings,'script-test');
assert.equal(changed.state,'host_changed');
assert.equal(changed.submitted,false);
assert.equal(changed.retryAllowed,false);
assert.equal(sent.length,1);
assert.deepEqual(readFileSync(path),original);
stale = false;
replace = true;
const first = runSelectedImage(ctx,settings,'script-test');
assert.equal(first.state,'image_unavailable');
assert.deepEqual(readFileSync(path),pixel(17));
assert.equal(sent.length,2);
replace = false;
writeFileSync(path,original);
const saved = runSelectedImage(ctx,settings,'script-test');
assert.equal(saved.state,'confirmed');
assert.equal(saved.verifiedByLookup,true);
assert.equal(saved.release,'not_attempted');
assert.equal(saved.retryAllowed,false);
assert.equal(saved.favoriteId,committed.favoriteId);
assert.equal(saved.requestId,committed.requestId);
assert.equal(lookups,1);
assert.notEqual(saved.requestId,first.requestId);
assert.notEqual(saved.requestId,changed.requestId);
assert.equal(sent.length,3);
// 仅测试底层重复请求。动作本身不能在结果未知时重发。
const replay = execute(cli,sent[2],{timeoutMs:10000});
assert.equal(replay.code,0);
const same = JSON.parse(replay.stdout).result;
assert.equal(same.favoriteId,saved.favoriteId);
assert.equal(same.requestId,saved.requestId);
assert.deepEqual(readFileSync(path),original);
unlinkSync(path);
rmdirSync(work);
console.log(JSON.stringify({ok:true, staleHost:changed.state, favoriteId:saved.favoriteId,
  verifiedByLookup:saved.verifiedByLookup, lookups, replayed:[committed.replayed,same.replayed],
  sourceRemoved:true, sha256, byteLength:original.length}));
