import assert from "node:assert/strict";
import fs from "node:fs";
import vm from "node:vm";

const source = fs.readFileSync(new URL("../../host/src-tauri/src/hover-popup.js", import.meta.url), "utf8");
class Element {
  constructor(title = null) { this.attrs = title == null ? {} : { title }; this.isConnected = true; }
  getAttribute(name) { return this.attrs[name] ?? null; }
  setAttribute(name, value) { this.attrs[name] = value; }
  closest() { return this; }
  contains(node) { return node === this; }
  getBoundingClientRect() { return { left: 20, top: 70, width: 200, height: 40 }; }
}
function fixture() {
  const calls = [], timers = new Map(), events = new Map(), mutations = [];
  let sequence = 0, now = 0;
  const document = { documentElement: {}, addEventListener: (name,fn) => events.set(name,fn) };
  const window = { addEventListener: (name,fn) => events.set(name,fn), __TAURI_INTERNALS__: {
    invoke: (name, args) => {
      let reject;
      const promise = new Promise((resolve,fail) => { reject = fail; });
      calls.push({ name, ...args.payload, reject }); return promise;
    }
  } };
  vm.runInNewContext(source, { window, document, Element, Node: Element, console,
    Date, getComputedStyle: () => ({ backgroundColor: "rgb(27, 27, 27)" }),
    setTimeout: (fn, delay = 0) => { timers.set(++sequence,{fn, due:now+delay}); return sequence; },
    clearTimeout: id => timers.delete(id),
    MutationObserver: class { constructor(fn) { mutations.push(fn); } observe() {} }
  });
  return { calls, api:window.__clipHostHoverPopup, fire:(name,event={})=>events.get(name)?.(event),
    advance:ms=>{
      const end=now+ms;
      for (;;) {
        const next=[...timers.entries()].filter(([,timer])=>timer.due<=end)
          .sort((a,b)=>a[1].due-b[1].due || a[0]-b[0])[0];
        if (!next) break;
        now=next[1].due;timers.delete(next[0]);next[1].fn();
      }
      now=end;
    }, mutate:()=>mutations.forEach(fn=>fn()) };
}
const checks = [];
{
  for (const kind of ["image","text","title"]) {
    const f=fixture(), target=new Element(kind==="title" ? "title content" : null);
    if (kind==="image") f.api.showImage(target,"image.png");
    else if (kind==="text") f.api.showText(target,"text content");
    else f.fire("mouseover",{target});
    f.advance(499);assert.equal(f.calls.length,0,`${kind} must not send show IPC or start native decoding before 500ms`);
    f.advance(1);assert.equal(f.calls.length,1);assert.equal(f.calls[0].action,kind==="image" ? "image" : "text");
  }
  checks.push("Image, explicit text, and title previews all wait the full 500ms before native show");
}
{
  const f=fixture(), a=new Element(), b=new Element();
  let staleError=false;
  const leave=f.api.showImage(a,"/api/clip/items/a/image",undefined,()=>staleError=true);
  f.advance(500);
  const old=f.calls.at(-1);
  f.api.showImage(b,"/api/clip/items/b/image");
  f.advance(499);
  const count=f.calls.length;leave(true);old.reject(new Error("old load failure"));await Promise.resolve();
  assert.equal(f.calls.length,count);assert.equal(staleError,false);
  f.advance(1);
  assert.equal(f.calls.at(-1).imageSrc,"/api/clip/items/b/image");
  assert.ok(f.calls.every((call,i)=>i===0 || call.ticket>f.calls[i-1].ticket));
  checks.push("Old cleanup and delayed errors cannot hide or replace the new image");
}
{
  const f=fixture(), target=new Element("完整文本\n保留换行");
  f.fire("mouseover",{target});assert.equal(target.getAttribute("title"),"");
  f.advance(500);assert.equal(f.calls.at(-1).text,"完整文本\n保留换行");
  assert.deepEqual(Array.from(f.calls.at(-1).anchor),[20,70,200,40]);
  f.fire("mouseout",{relatedTarget:null});assert.equal(target.getAttribute("title"),"完整文本\n保留换行");
  assert.equal(f.calls.at(-1).force,false);
  f.fire("pointerdown");assert.equal(f.calls.at(-1).force,true);
  const count=f.calls.length;f.fire("pointerdown");assert.equal(f.calls.length,count);
  checks.push("Text keeps newlines, suppresses duplicate Chromium titles, and idle input sends no IPC");
}
{
  const f=fixture(), target=new Element("scan past");
  f.fire("mouseover",{target});f.advance(499);f.fire("mouseout",{relatedTarget:null});f.advance(1000);
  assert.equal(f.calls.length,0);assert.equal(target.getAttribute("title"),"scan past");
  f.fire("mouseover",{target});target.setAttribute("title","updated by React");f.fire("scroll");
  assert.equal(target.getAttribute("title"),"updated by React");
  checks.push("Leaving during the delay cancels text; cleanup preserves newer DOM titles");
}
{
  const f=fixture(), a=new Element(), b=new Element();
  const leave=f.api.showText(a,"old target");f.advance(400);
  f.api.showText(b,"new target");f.advance(100);assert.equal(f.calls.length,0);
  f.advance(399);leave(true);assert.equal(f.calls.length,0);
  f.advance(1);assert.equal(f.calls.length,1);assert.equal(f.calls[0].text,"new target");
  checks.push("Changing targets restarts the full delay and old cleanup cannot cancel the new target");
}
{
  const f=fixture(), target=new Element();
  const leave=f.api.showImage(target,"image.png");f.advance(400);
  f.fire("mouseout",{relatedTarget:null});f.advance(200);assert.equal(f.calls.length,0);
  f.fire("mouseover",{target});f.advance(499);assert.equal(f.calls.length,0);
  f.advance(1);assert.equal(f.calls.at(-1).action,"image");
  const count=f.calls.length;f.fire("mouseout",{relatedTarget:null});assert.equal(f.calls.length,count);
  leave();assert.equal(f.calls.at(-1).action,"hide");assert.equal(f.calls.at(-1).force,false);
  checks.push("A thumbnail re-entered during React leave grace re-arms 500ms; visible images retain their cleanup grace");
}
{
  for (const cancel of ["pointerdown","contextmenu","scroll","resize","removed"]) {
    const f=fixture(), target=new Element();f.api.showImage(target,"image.png");f.advance(499);
    if (cancel==="removed") { target.isConnected=false;f.mutate(); }
    else f.fire(cancel,{button:2});
    f.fire("mouseover",{target});f.advance(1000);
    assert.equal(f.calls.length,0,`${cancel} must cancel pending image work`);
  }
  for (const cancel of ["pointerdown","contextmenu"]) {
    const f=fixture(), target=new Element();f.api.showText(target,"right-click target");f.advance(500);
    f.fire(cancel,{button:2});assert.equal(f.calls.at(-1).action,"hide");assert.equal(f.calls.at(-1).force,true);
    const count=f.calls.length;f.fire("contextmenu",{button:2});f.advance(1000);assert.equal(f.calls.length,count);
  }
  checks.push("Right-click/contextmenu cancel before or after show; scroll, resize, and removal cancel pending work");
}
{
  const f=fixture(), target=new Element();let fallback=false;
  f.api.showImage(target,"unsupported.svg",undefined,()=>fallback=true);
  f.advance(500);
  f.calls.at(-1).reject(new Error("format unavailable"));await Promise.resolve();
  assert.equal(fallback,true);assert.equal(f.calls.at(-1).action,"hide");assert.equal(f.calls.at(-1).force,true);
  f.api.showImage(target,"image.png");target.isConnected=false;f.mutate();
  const count=f.calls.length;f.advance(1000);assert.equal(f.calls.length,count);
  target.isConnected=true;f.api.showImage(target,"image.png");f.advance(500);target.isConnected=false;f.mutate();
  assert.equal(f.calls.at(-1).action,"hide");assert.equal(f.calls.at(-1).force,true);
  checks.push("Current native failures fall back; removed targets force-close pending previews");
}
{
  const f=fixture(), target=new Element();f.api.showImage(target,"image.png");
  f.fire("mouseover",{target:new Element("parent title")});f.advance(500);
  assert.equal(f.calls.filter(call=>call.action==="text").length,0);
  f.fire("resize");assert.equal(f.calls.at(-1).action,"hide");assert.equal(f.calls.at(-1).force,true);
  checks.push("Image previews take precedence; resize closes the surface");
}
{
  const f=fixture(), row=new Element("image row title"), target=new Element();
  target.closest=()=>row;
  const leave=f.api.showImage(target,"image.png");
  assert.equal(row.getAttribute("title"),"");
  f.advance(499);assert.equal(f.calls.length,0);
  f.advance(1);assert.equal(f.calls.at(-1).action,"image");
  leave(true);assert.equal(row.getAttribute("title"),"image row title");
  checks.push("An inherited Chromium title cannot bypass the image delay and restores on cleanup");
}
console.log(JSON.stringify({ok:true,checks},null,2));
