// 只从仓库内的空白示例生成，不接受私有配置或用户路径作为模板。
import {readFileSync} from 'node:fs';
import {makePackage} from './package.mjs';
const read = name => readFileSync(new URL(name, import.meta.url), 'utf8').replace(/\r\n/g, '\n');
const files = ['action.json', 'check.mjs', 'main.mjs', 'selected.mjs'];
const source = Object.fromEntries(files.map(name => [name, read('../../examples/omnitrigger-favorite/' + name)]));
// 检查空白模板的设置和禁用状态，防止打包已填写本机路径的副本。
makePackage(source, {cli:'D:\\Clip\\eaclip-cli.exe', host:'D:\\Clip\\cliphost-app.exe', dataRoot:'D:\\Clip\\data'});
const pkg=read('package.mjs').replace(/^export (?=function )/gm,'');
const script='(function(){\n"use strict";\n'+pkg+'\nconst source='+JSON.stringify(source).replaceAll('<','\\u003c')+';\n('+page.toString()+')();\n})();';
if(/<\/script/i.test(script))throw Error('非法脚本内容');
const result=read('layout.html').replace('/*PACK*/',()=>script);
process.stdout.write(result.replace(/\r\n/g, '\n'));
function page(){
  const by=id=>document.getElementById(id);
  const keys=['cli','host','dataRoot'];
  const form=by('paths');
  const status=by('status');
  const selection=by('selectionEnabled');
  const dirty=new Set();
  const values=()=>Object.fromEntries(keys.map(k=>[k,by(k).value]));
  const renderMode=()=>{
    by('mode').textContent=selection.checked?'检查和选图收藏':'只开启检查';
    by('summary').textContent=selection.checked
      ?'选中一张本地 PNG 并确认后，Clip 会保存副本。截图和自动释放原图仍然关闭。'
      :'截图、写入收藏和自动释放原图均已关闭。检查会读取程序状态和文件回传能力。';
    by('capture-steps').hidden=selection.checked;
    by('selection-steps').hidden=!selection.checked;
  };
  const render=()=>{
    const errors=validateFields(values());
    for(const k of keys){
      const msg=dirty.has(k)?errors[k]:'';
      by(k).setAttribute('aria-invalid',msg?'true':'false');
      by(k+'-hint').textContent=msg||by(k).dataset.info;
      by(k+'-hint').classList.toggle('bad',!!msg);
    }
    by('count').textContent=(keys.length-keys.filter(k=>errors[k]).length)+' / 3';
    return keys.find(k=>errors[k]);
  };
  for (const k of keys){
    by(k).addEventListener('blur',()=>{if(by(k).value)dirty.add(k);render()});
    by(k).addEventListener('input',()=>{status.textContent='';render()});
  }
  selection.addEventListener('change',()=>{status.textContent='';renderMode()});
  const reset=()=>{form.reset();status.textContent='';dirty.clear();renderMode();render()};
  by('clear').onclick=()=>{reset();by('cli').focus()};
  form.addEventListener('submit',event=>{
    event.preventDefault();
    keys.forEach(k=>dirty.add(k));
    const first=render();
    if (first) {by(first).focus();status.textContent='请先核对标记的路径。';return}
    try {
      const bytes=makePackage(source,values(),selection.checked);
      const a=document.createElement('a');
      const url=URL.createObjectURL(new Blob([bytes],{type:'application/zip'}));
      a.download='omnitrigger-favorite.zip';a.href=url;
      document.body.append(a);a.click();a.remove();
      setTimeout(()=>URL.revokeObjectURL(url),30000);
      status.textContent=selection.checked
        ?'已生成启用选图收藏的 ZIP。截图仍关闭，请解压到独立动作目录。'
        :'已生成只开启检查的 ZIP。请解压到独立动作目录。';
    } catch {
      status.textContent='未能生成动作包。请核对路径和模板。';
    }
  });
  window.addEventListener('pagehide',reset);
  window.addEventListener('pageshow',()=>{renderMode();render()});
  renderMode();
  render();
}
