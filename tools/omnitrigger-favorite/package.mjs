// 输入模板来自随页面分发的可信动作源码。这里仅改固定设置，不加载或执行源码。
const readyZipFiles = ['action.json', 'check.mjs', 'main.mjs', 'selected.mjs'];
const readyZipKeys = ['cli', 'host', 'dataRoot'];

// 一次性取得数据属性，禁止多余字段和访问器，避免校验与写入读到不同的值。
function readyZipRecord(input, keys) {
  try {
    if (!input || typeof input !== 'object' || Array.isArray(input)) return null;
    const proto = Object.getPrototypeOf(input);
    if (proto !== null && proto !== Object.prototype) return null;
    const fields = Object.getOwnPropertyDescriptors(input);
    const result = Object.create(null);
    for (const key of Reflect.ownKeys(fields)) {
      const field = fields[key];
      if (!keys.includes(key) || !field.enumerable || !Object.hasOwn(field, 'value')) return null;
      result[key] = field.value;
    }
    return result;
  } catch {
    return null;
  }
}

// 与 main.mjs 的 clean、local 和正常模式下的 configured 一致。实际文件状态由动作运行时检查。
function readyZipLocal(path) {
  if (typeof path !== 'string' || path.length > 32767 || path !== path.trim() ||
      /[\x00-\x1f\x7f-\x9f\ud800-\udfff]/u.test(path) || !/^[A-Za-z]:\\/.test(path)) return false;
  return path.slice(3).split('\\').every(part => part && !/[. ]$|[<>:"/|?*]/.test(part) &&
    !/^(?:OneDrive.*|Dropbox|iCloud.*|Google Drive.*)$/i.test(part) &&
    !/^(?:con|conin\$|conout\$|prn|aux|nul|com[0-9¹²³]|lpt[0-9¹²³]) *(?:\.|$)/i.test(part));
}

function readyZipErrors(fields) {
  if (!fields) return {cli: '请只填写命令行工具、宿主和数据目录三个字段。'};
  const errors = {};
  if (!readyZipLocal(fields.cli) || !/\\eaclip-cli\.exe$/i.test(fields.cli)) {
    errors.cli = '请填写 eaclip-cli.exe 的本机绝对路径。';
  }
  if (!readyZipLocal(fields.host) || !/\\cliphost-(app|gpui)\.exe$/i.test(fields.host)) {
    errors.host = '请填写 cliphost-app.exe 或 cliphost-gpui.exe 的本机绝对路径。';
  }
  if (!readyZipLocal(fields.dataRoot)) errors.dataRoot = '请填写本机数据目录的绝对路径。';
  return errors;
}

export function validateFields(fields) {
  return readyZipErrors(readyZipRecord(fields, readyZipKeys));
}

function readyZipConfigure(main, fields, selectionEnabled) {
  const lines = main.split('\n');
  const start = lines.indexOf('const SETTINGS = {');
  const settings = [
    ['checkEnabled', 'false', true],
    ['enabled', 'false', false],
    ['selectionEnabled', 'false', selectionEnabled],
    ['releaseOnConfirmed', 'false', false],
    ['cli', "''", fields.cli],
    ['host', "''", fields.host],
    ['dataRoot', "''", fields.dataRoot],
    ['parentId', 'null', null],
    ['title', 'null', null],
  ];
  if (start < 0 || lines[start + settings.length + 1] !== '};' ||
      lines.filter(line => /^\s*const\s+SETTINGS\b/.test(line)).length !== 1) {
    throw new Error('未找到唯一的动作配置。');
  }
  for (const [index, [key, original, value]] of settings.entries()) {
    const pos = start + 1 + index;
    const prefix = '  ' + key + ': ';
    const expected = prefix + original + ',';
    const line = lines[pos];
    const suffix = line.slice(expected.length);
    if (!line.startsWith(expected) || (suffix && !suffix.startsWith(' //'))) {
      throw new Error('动作配置模板已变化。');
    }
    const literal = JSON.stringify(value).replace(/\u2028/g, '\\u2028').replace(/\u2029/g, '\\u2029');
    lines[pos] = prefix + literal + ',' + suffix;
  }
  return lines.join('\n');
}

function readyZipCrc(bytes) {
  let crc = 0xffffffff;
  for (const byte of bytes) {
    crc ^= byte;
    for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

// ZIP32 使用 UTF-8 和不压缩模式，固定日期为 1980-01-01，重复生成的字节相同。
function readyZipStore(files) {
  const encoder = new TextEncoder();
  const entries = readyZipFiles.map(file => {
    const bytes = encoder.encode(files[file]);
    return {name: encoder.encode(file), bytes, crc: readyZipCrc(bytes)};
  });
  const localSize = entries.reduce((n, e) => n + 30 + e.name.length + e.bytes.length, 0);
  const centralSize = entries.reduce((n, e) => n + 46 + e.name.length, 0);
  const size = localSize + centralSize + 22;
  if (size > 0xffffffff) throw new Error('动作包过大。');
  const bytes = new Uint8Array(size);
  const view = new DataView(bytes.buffer);
  let pos = 0;
  const u16 = n => { view.setUint16(pos, n, true); pos += 2; };
  const u32 = n => { view.setUint32(pos, n, true); pos += 4; };
  const append = data => { bytes.set(data, pos); pos += data.length; };
  function header(entry) {
    u16(20); u16(0x800); u16(0);
    u16(0); u16(0x21);
    u32(entry.crc); u32(entry.bytes.length); u32(entry.bytes.length);
    u16(entry.name.length); u16(0);
  }
  for (const entry of entries) {
    entry.offset = pos;
    u32(0x04034b50);
    header(entry);
    append(entry.name);
    append(entry.bytes);
  }
  for (const entry of entries) {
    u32(0x02014b50); u16(20);
    header(entry);
    u16(0); u16(0); u16(0); u32(0); u32(entry.offset);
    append(entry.name);
  }
  u32(0x06054b50); u16(0); u16(0);
  u16(entries.length); u16(entries.length);
  u32(centralSize); u32(localSize); u16(0);
  return bytes;
}

export function makePackage(source, fields, selectionEnabled = false) {
  if (typeof selectionEnabled !== 'boolean') throw new Error('选图收藏开关无效。');
  const paths = readyZipRecord(fields, readyZipKeys);
  const error = Object.values(readyZipErrors(paths))[0];
  if (error) throw new Error(error);
  const files = readyZipRecord(source, readyZipFiles);
  if (!files || readyZipFiles.some(name => {
    const text = files[name];
    return typeof text !== 'string' || !text.trim() || /[\r\ud800-\udfff]/u.test(text);
  })) throw new Error('动作包模板不完整或格式错误。');
  files['main.mjs'] = readyZipConfigure(files['main.mjs'], paths, selectionEnabled);
  try {
    return readyZipStore(files);
  } catch {
    throw new Error('无法生成动作包。');
  }
}
