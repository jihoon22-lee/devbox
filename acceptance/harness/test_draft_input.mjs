// Both scripts run in isolated fake windows sharing only the fresh profile. No browser or debug port.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { createContext, runInContext } from "node:vm";

const file = new URL("./draft-steps.js", import.meta.url);
const probe = readFileSync(file, "utf8");
const origin = "http://tauri.localhost";
const binding = "a".repeat(40) + ":39001:31";
const capture = "popout-capture-main";
const paths = { main: "/", [capture]: "/popout/capture", "popout-note-73372d64726166742e6d64": "/popout/note/s7-draft.md" };
const monitor = join(process.argv[2] ?? fileURLToPath(new URL("../../", file)), "app/src-tauri/src/platform/draft_input.js");

function profile() {
  const values = new Map();
  const channels = new Set();
  class Channel {
    constructor(name) { this.name = name; channels.add(this) }
    postMessage(data) {
      for (const other of channels) {
        if (other !== this && this.name === other.name) {
          queueMicrotask(() => other.onmessage?.({ data }));
        }
      }
    }
    close() { channels.delete(this) }
  }
  return (label, prepare = () => {}, install = true, phase = "complete") => {
    const draft = { lease: 5, revision: 0, hasDraft: false };
    const field = { isConnected: true, value: "" };
    const responses = {
      "plugin:app|identifier": "io.github.jihoon22lee.devbox.accept",
      "plugin:window|is_visible": label !== capture, capture_has_draft: draft,
    };
    const events = new Map();
    let inspectFrames;
    const counts = new Map();
    const navigation = { type: "navigate" };
    let elapsed = 0;
    const t = {
      metadata: { currentWindow: { label }, currentWebview: { label } },
      invoke: async name => {
        assert.ok(Object.hasOwn(responses, name));
        return responses[name];
      },
    };
    const env = {
      __TAURI_INTERNALS__: t, length: 0, closed: false, opener: null,
      location: { origin, href: origin + paths[label] },
      navigator: { userActivation: { hasBeenActive: false } },
      performance: {
        now: () => elapsed, getEntriesByType: type => type === "navigation" ? [navigation] : [],
        eventCounts: { get: name => counts.has(name) ? counts.get(name) : 0 },
      },
      crypto, BroadcastChannel: Channel,
      MutationObserver: class { constructor(callback) { inspectFrames = callback } observe() {} },
      setTimeout: (fn, ms) => {
        if (ms !== 100) return setTimeout(fn, ms);
        elapsed += ms;
        fn();
      },
      clearTimeout,
      addEventListener: (name, fn, capture) => {
        if (capture === true || capture?.capture) events.set(name, fn);
      },
      localStorage: {
        getItem: key => values.get(key) ?? null,
        setItem: (key, value) => values.set(key, value),
        removeItem: key => values.delete(key),
      },
      sessionStorage: { getItem: () => null },
      document: {
        readyState: "loading", documentElement: null, referrer: "",
        querySelector: () => field, querySelectorAll: q => q.includes("textarea") ? [field] : [],
      },
    };
    const context = createContext(env);
    runInContext("globalThis.top = globalThis.window = globalThis", context);
    const installMonitor = () => runInContext(readFileSync(monitor, "utf8"), context)(binding);
    const call = (step, request = binding) => runInContext(probe, context)(step, origin, request);
    const fire = (name, trusted = true) => events.get(name)({ isTrusted: trusted });
    const test = { draft, field, responses, t, counts, navigation, env, values, fire, call, installMonitor, frames: (records = []) => inspectFrames(records) };
    prepare(test);
    if (install) installMonitor();
    test.interactive = () => {
      env.document.documentElement ??= { nodeType: 1, localName: "html", querySelector: () => null };
      env.document.readyState = "interactive";
    };
    test.complete = () => {
      events.get("DOMContentLoaded")?.({ isTrusted: true });
      env.document.readyState = "complete";
    };
    if (phase !== "loading") test.interactive();
    if (phase === "complete") test.complete();
    if (label === "main") env.location.href = origin + "/agents?view=list";
    return test;
  };
}

// No user activation alone is insufficient proof when the document-start code did not run.
assert.equal(await profile()("main", undefined, false).call("start"), "state");

async function fixture(step, expected, setup = () => {}) {
  const make = profile();
  const main = make("main"), hidden = make(capture);
  const view = step === "empty" ? hidden : main;
  setup(view);
  assert.equal(await view.call(step), expected);
  if (step === "empty" && expected === "checked") {
    view.fire("keydown");
    assert.equal(await view.call("first"), "interrupted");
    assert.equal(view.field.value, "");
  }
}
await fixture("start", "checked");
await fixture("empty", "checked");
await fixture("start", "checked", ({ env }) => { env.navigator.userActivation.hasBeenActive = true });
await fixture("start", "origin", ({ env }) => { env.location.origin = "private" });
await fixture("start", "route", ({ env }) => { env.location.href += "&private" });
await fixture("start", "windowLabel", ({ t }) => { t.metadata.currentWindow.label = "private" });
await fixture("start", "webviewLabel", ({ t }) => { t.metadata.currentWebview.label = "private" });
await fixture("start", "identifier", ({ responses }) => { responses["plugin:app|identifier"] = "private" });
await fixture("empty", "visibility", ({ responses }) => { responses["plugin:window|is_visible"] = true });
await fixture("start", "dialog", ({ env }) => { env.document.querySelectorAll = () => [{}] });
await fixture("start", "lease", ({ draft }) => { draft.lease = 0 });
await fixture("start", "revision", ({ draft }) => { draft.revision = 1 });
await fixture("start", "draftFlag", ({ draft }) => { draft.hasDraft = true });
await fixture("empty", "timeout", ({ env }) => { env.document.querySelector = () => null });
await fixture("empty", "field", ({ field }) => { field.disabled = true });
await fixture("empty", "field", ({ field }) => { field.value = "private" });
await fixture("empty", "storage", ({ env }) => { env.sessionStorage.getItem = () => "private" });
await fixture("empty", "storage", ({ env }) => { env.sessionStorage.getItem = () => { throw Error("private") } });
await fixture("start", "interrupted", ({ values }) => { values.set("s7.draft.interrupted", "1") });
await fixture("start", "identifier", ({ t }) => { t.invoke = async () => { throw Error("private") } });
await fixture("reconfirmed", "prompt", ({ draft, env }) => {
  Object.assign(draft, { revision: 2, hasDraft: true });
  env.__s7Draft = { lease: 5, revision: 1, original: { discard: {} } };
});

// Unknown or positive activation at creation, missed input, and reloaded documents fail closed.
for (const change of [
  ({ env }) => { env.navigator.userActivation.hasBeenActive = true },
  ({ env }) => { delete env.navigator.userActivation },
  ({ env }) => { delete env.performance.eventCounts },
  ({ counts }) => { counts.set("pointerup", undefined) },
  ({ counts }) => { counts.set("touchend", 1) },
  ({ counts }) => { counts.set("keydown", 1) },
  ({ navigation }) => { navigation.type = "reload" },
  ({ env }) => { env.document.readyState = "complete" },
  ({ env }) => { env.document.documentElement = {} },
  ({ env }) => { env.top = {} },
  ({ env }) => { env.length = 1 },
  ({ env }) => { env.location.href = origin + "/agents" },
  ({ env }) => { env.location.origin = "https://private.invalid" },
  ({ t }) => { t.metadata.currentWebview.label = capture },
  ({ env }) => { env.__s7DraftInput = () => "checked" },
  ({ env }) => { env.localStorage.setItem = () => { throw Error("private") } },
  ({ env }) => { env.localStorage.setItem = () => {} },
  ({ env }) => { delete env.BroadcastChannel },
]) {
  const make = profile(), main = make("main", change);
  make(capture);
  assert.notEqual(await main.call("start"), "checked");
}

for (const name of ["pointerdown", "pointerup", "mousedown", "mouseup", "keydown", "keyup", "touchstart",
                    "touchend", "click", "contextmenu", "input", "beforeinput", "compositionstart",
                    "compositionupdate", "compositionend", "cut", "paste", "drop", "wheel"]) {
  const make = profile(), main = make("main");
  main.fire(name);  // Before capture initialization, A2 and CDP.
  const hidden = make(capture);
  assert.equal(await main.call("start"), "interrupted");
  assert.equal(await hidden.call("empty"), "interrupted");
  assert.equal(main.values.get("s7.draft.interrupted"), "1");
  assert.ok([...main.values.values()].every(value => value === "1"));
}
for (const change of [
  ({ env }) => { env.document.documentElement = {} },
  ({ env }) => { env.navigator.userActivation = { hasBeenActive: true } },
  ({ env }) => { env.length = 1 },
  ({ env }) => { env.localStorage.getItem = () => { throw Error("private") } },
  ({ env }) => { env.performance.eventCounts = { get: () => 0 } },
  ({ values }) => { values.clear() },
  ({ counts }) => { counts.set("touchend", 1) },
  ({ counts }) => { counts.set("keydown", undefined) },
  ({ env, frames }) => { env.length = 1; frames(); env.length = 0 },
  ({ fire }) => { fire("pagehide") },
  ({ installMonitor }) => { installMonitor() },
]) {
  const make = profile(), main = make("main"), hidden = make(capture);
  assert.equal(await hidden.call("empty"), "checked");
  change(main);
  assert.notEqual(await hidden.call("first"), "checked");
  assert.equal(hidden.field.value, "");
}
{
  const make = profile(), main = make("main"), hidden = make(capture);
  const desc = Object.getOwnPropertyDescriptor(main.env, "__s7DraftInput");
  assert.ok(!desc.configurable && !desc.writable && Object.isFrozen(desc.value));
  assert.equal(await main.call("start", binding + "1"), "state");
  assert.notEqual(await hidden.call("empty"), "checked");
}
{
  const make = profile(), main = make("main"), hidden = make(capture);
  hidden.fire("input", false);
  main.fire("click", false);
  main.env.navigator.userActivation.hasBeenActive = true;
  assert.equal(await main.call("start"), "checked");
  assert.equal(await hidden.call("empty"), "checked");
  main.env.navigator.userActivation.hasBeenActive = false;
  assert.notEqual(await hidden.call("first"), "checked");
}
{
  const make = profile(), main = make("main"), hidden = make(capture);
  assert.equal(await hidden.call("empty"), "checked");
  // Even a write failure cannot erase the stop signal between steps.
  main.env.localStorage.setItem = main.env.localStorage.removeItem = () => { throw Error("private") };
  main.fire("wheel");
  assert.equal(await hidden.call("first"), "interrupted");
}
{
  const make = profile(), main = make("main"), hidden = make(capture);
  assert.equal(await hidden.call("empty"), "checked");
  const invoke = hidden.t.invoke;
  hidden.t.invoke = async name => { main.fire("paste"); return invoke(name) };
  assert.equal(await hidden.call("first"), "interrupted");
}
{
  const make = profile(), main = make("main");
  make(capture);
  make(capture);
  assert.notEqual(await main.call("start"), "checked");
}
{
  const make = profile(), main = make("main");
  make(capture);
  const note = make("popout-note-73372d64726166742e6d64");
  assert.ok(await main.env.__s7DraftInput.peers(binding, "main", true));
  note.fire("compositionstart");
  assert.equal(await main.call("start"), "interrupted");
}
for (const install of [true, false]) {
  const make = profile();
  const main = make("main", ({ env }) => {
    const fake = Object.freeze(Object.assign(() => "checked", { peers: async () => true }));
    Object.defineProperty(env, "__s7DraftInput", { value: fake });
  }, install);
  make(capture);
  assert.notEqual(await main.call("start"), "checked");
}


// In a single task, a frame may be attached and removed before the observer sees window.length.
for (const nodes of ["addedNodes", "removedNodes"]) {
  for (const [name, nested, blocked] of [["iframe", false, true], ["frame", false, true],
                                          ["div", true, true], ["div", false, false]]) {
    const make = profile(), main = make("main");
    make(capture);
    const element = { nodeType: 1, localName: name, querySelector: query => {
      assert.equal(query, "iframe,frame");
      return nested ? {} : null;
    }};
    main.frames([{ addedNodes: [], removedNodes: [], [nodes]: [element] }]);
    assert.equal((await main.call("start")) === "checked", !blocked);
  }
}

// The target list can have the note URL before its first navigation commits.
const noteLabel = "popout-note-73372d64726166742e6d64";
function blankNote(make) {
  const blank = make(noteLabel, undefined, false);
  blank.env.location = { origin: "null", href: "about:blank" };
  delete blank.env.__TAURI_INTERNALS__;
  return blank;
}
{
  const make = profile(), main = make("main");
  make(capture);
  const blank = blankNote(make);
  assert.equal(await blank.call("notePages"), "blank");
  assert.equal(await main.call("notePeers"), "checked");
  assert.equal(await blank.call("noteReady"), "origin");
  const initial = make(noteLabel, undefined, false, "loading");
  assert.equal(await initial.call("notePages"), "loading");
  initial.interactive();
  assert.equal(await initial.call("notePages"), "state");
  const note = make(noteLabel, undefined, true, "loading");
  const calls = [], invoke = note.t.invoke;
  note.t.invoke = name => { calls.push(name); return invoke(name) };
  assert.equal(await note.call("notePages"), "loading");
  note.interactive();
  assert.equal(await note.call("notePages"), "checked");
  assert.deepEqual(calls, []);
  assert.ok(!("__s7Draft" in note.env));
  Object.assign(note.field, { textContent: "s7-draft-fixture", closest: () => null });
  assert.equal(await note.call("noteReady"), "checked");
  assert.equal(await note.call("noteReady"), "state");
}
for (const change of [
  ({ env }) => { env.location.href += "#other" },
  ({ env }) => { env.location.origin = "https://other.invalid" },
  ({ env }) => { env.navigator.userActivation.hasBeenActive = true },
  ({ counts }) => { counts.set("keydown", 1) },
  ({ counts }) => { counts.set("keypress", 1) },
  ({ env }) => { env.document.body = { childNodes: [{}] } },
]) {
  const blank = blankNote(profile());
  change(blank);
  assert.notEqual(await blank.call("notePages"), "blank");
}
for (const phase of ["loading", "complete"]) {
  for (const [change, reason] of [
    [note => { note.env.location.origin = "https://other.invalid" }, "origin"],
    [note => { note.env.location.href += "?other" }, "route"],
    [note => { note.t.metadata.currentWindow.label = "main" }, "windowLabel"],
    [note => note.fire("keydown"), "interrupted"],
    [(_, main) => main.fire("paste"), "interrupted"],
    [(_, main, hidden) => hidden.fire("click"), "interrupted"],
  ]) {
    const make = profile(), main = make("main"), hidden = make(capture);
    const note = make(noteLabel, undefined, true, phase);
    change(note, main, hidden);
    assert.equal(await note.call("notePages"), reason);
    if (reason === "interrupted") assert.equal(await main.call("notePeers"), reason);
  }
}
{
  const make = profile();
  make("main");
  make(capture);
  const fake = make(noteLabel, ({ env }) => {
    const value = Object.freeze(Object.assign(() => "checked", { peers: async () => true }));
    Object.defineProperty(env, "__s7DraftInput", { value });
  }, false);
  assert.equal(await fake.call("notePages"), "storage");
  assert.equal(await make(noteLabel, undefined, false).call("notePages"), "state");
}

// popout_create can return while a deferred script still holds up DOMContentLoaded.
// The new note receives the main window's probe even before a reply from it is required.
async function openNote(phase, intervene) {
  const make = profile(), main = make("main");
  make(capture);
  assert.equal(await main.call("start"), "checked");
  main.draft.revision = 3;
  const invoke = main.t.invoke;
  let note;
  main.t.invoke = async name => {
    if (name !== "popout_create") return invoke(name);
    const label = "popout-note-73372d64726166742e6d64";
    note = make(label, undefined, true, phase);
    intervene?.(note);
    return label;
  };
  const result = await main.call("noteOpened");
  return { main, note, result };
}
for (const phase of ["loading", "complete", "interactive"]) {
  const { main, note, result } = await openNote(phase);
  assert.equal(result, "checked", phase);
  if (phase === "loading") note.interactive();
  if (phase !== "complete") note.complete();
  assert.equal(await main.env.__s7DraftInput.peers(binding, "main", true), true);
}
for (const change of [
  note => note.fire("keydown"),
  note => note.fire("click"),
  note => { note.env.document.documentElement = null },
  note => { note.env.document.readyState = "complete" }, // Missing DOMContentLoaded.
  note => { note.frames(); note.env.document.documentElement = {} },
  note => { note.frames([{target: note.env.document, addedNodes: [], removedNodes: [note.env.document.documentElement]}]) },
  note => { note.complete(); note.complete() },
]) {
  assert.equal((await openNote("interactive", change)).result, "interrupted");
}
for (const change of [
  note => note.fire("input"),
  note => { note.env.document.documentElement = {} },
  note => { note.env.document = { ...note.env.document } },
]) {
  const { main, note, result } = await openNote("interactive");
  assert.equal(result, "checked");
  change(note);
  note.complete();
  assert.equal(await main.env.__s7DraftInput.peers(binding, "main", true), false);
}

for (const step of ["chatStart", "chatReserve", "chatEnd", "chatReturn", "note100", "note125", "note150", "runView"]) {
  const make = profile(), main = make("main"), hidden = make(capture);
  main.env.location.href = origin + "/other";
  assert.equal(await main.call(step), "route");
  main.env.location.href = origin + "/agents";
  hidden.fire("keydown");
  assert.equal(await main.call(step), "interrupted");
}
{
  const make = profile(), main = make("main");
  make(capture);
  make(noteLabel);
  assert.equal(await main.call("runView"), "window");
}

function viewFixture() {
  const make = profile(), main = make("main"), captureWindow = make(capture);
  const { env } = main, doc = env.document;
  const entries = new Map();
  const put = (selector, el) => { entries.set(selector, el); return el };
  function element(textContent = "", click = () => {}) {
    return {
      isConnected: true, closest: () => null, getClientRects: () => [1], textContent, click,
      querySelector: selector => entries.get(selector),
      querySelectorAll: selector => entries.get(selector) ?? [],
      focus() { doc.activeElement = this },
    };
  }
  Object.assign(doc, element());
  env.KeyboardEvent = class { constructor(type, fields) { Object.assign(this, fields, { type }) } };
  const section = (name, path) => put('nav button[aria-label="' + name + '"]', element(name, () => {
    env.location.href = origin + path;
  }));
  return { main, captureWindow, doc, env, element, section, put, entries };
}
{
  const { main, doc, env, element, section, put } = viewFixture();
  doc.documentElement.style = { zoom: "1" };
  section("설정", "/settings");
  section("노트", "/notes");
  const scale = Object.assign(Object.create({ set value(n) { this.n = n } }), element(), {
    dispatchEvent() {}, blur() { doc.documentElement.style.zoom = String(Number(this.n)/100) },
  });
  env.Event = class {};
  put('section[aria-label="일반 설정"] input[type="number"][max="150"]', scale);
  put('button[data-note="s7-table.md"]', element());
  put('[data-pane-target*="s7-table.md"]', element());
  const cell = element("2026-12-26", () => cell.focus());
  put('[role="gridcell"]', [cell]);
  const selector = '[data-editing] input[type="text"]';
  cell.dispatchEvent = event => {
    if(event.key==="Escape"){
      assert.equal(doc.activeElement,cell);
      editor.focus();
      return;
    }
    assert.equal(event.key, "Enter");
    const date = put(selector, Object.assign(element(), { value: cell.textContent }));
    date.focus();
    date.dispatchEvent = e => { assert.equal(e.key,"Escape"); cell.focus() };
  };
  put('button[aria-label="달력 열기"]', element());
  const editor = put('[role="textbox"][contenteditable="true"][aria-readonly="false"]', element("s7-body"));
  const menu = put('button[aria-label="전체 메뉴"]', element());
  menu.dispatchEvent = event => {
    assert.equal(event.key,"Enter");
    put('[role="menu"]', Object.assign(element(), {dispatchEvent(e) { assert.equal(e.key,"Escape"); menu.focus() }}));
  };
  for (const n of [100,125,150]) {
    assert.equal(await main.call("note"+n), "checked");
    assert.equal(doc.documentElement.style.zoom, String(n/100));
  }
  assert.equal(await main.call("note150"), "state");
}
{
  const { main, element, section, put } = viewFixture();
  section("실행", "/runs");
  put('[data-run-row="personal/task/s7-same"]', element("개인 · 이 PC"));
  put('[data-run-row^="project:"][data-run-row$="/task/s7-same"]', element("P-TOOLS · 프로젝트 파일"));
  for(const label of ["s7-same · 개인 시작", "s7-same · P-TOOLS 시작"]) {
    put('button[aria-label="'+label+'"]', element());
  }
  put('[data-run-row="personal/schedule/s7-skip"]', element("사용 안 함"));
  const more = put('button[aria-label="s7-skip 더 보기"]', element());
  more.dispatchEvent = event => {
    assert.equal(event.key,"Enter");
    put('[role="menuitem"]', [element("예약 사용…")]);
  };
  put('[role="dialog"]', element("s7-same"));
  put("dt", [Object.assign(element("놓친 예약"), { nextElementSibling: element("건너뛰기 설명") })]);
  put("button", [element("닫기")]);
  const invoke = main.t.invoke;
  main.t.invoke = async (name, params) => {
    if(name!=="plugin:event|emit_to") return invoke(name);
    assert.equal(params.event,"devbox://navigate");
    assert.equal(params.payload.search.owner,"personal");
    assert.equal(params.payload.search.task,"s7-same");
    put('[data-run-row="personal/task/s7-same"] [aria-current="true"]', element());
  };
  assert.equal(await main.call("runView"), "checked");
}
{
  const { main, doc, env, element, put } = viewFixture();
  const form = put('[role="dialog"]', element());
  env.dispatchEvent = e => {assert.equal(e.code,"KeyN")};
  env.Event = class {constructor(type,fields){Object.assign(this,fields,{type})}};
  env.HTMLInputElement = class {set checked(value){this.selected=value}};
  put('[role="combobox"][aria-label="도구"]', Object.assign(element(), { title:"s7 chat" }));
  put('[role="combobox"][aria-label="프로젝트"]', Object.assign(element(), { title:"P-TOOLS" }));
  put("label", [element("프로젝트"),element("대화")]);
  put('input[type="radio"]', Object.assign(element(), {
    dispatchEvent(e){assert.equal(e.type,"click");this.checked=this.selected},
  }));
  const prompt = Object.assign(Object.create({get value(){return this.n??""},set value(n){this.n=n}}), element(), {dispatchEvent(){}});
  put('textarea[id$="-prompt"]', prompt);
  const log = put('[role="log"][aria-label="대화"]', Object.assign(element("s7-never-run"), {
    scrollTop:960, scrollHeight:1440, clientHeight:480, dataset:{following:"true"}, checkVisibility:()=>true,
    getBoundingClientRect:()=>({top:120,bottom:600,left:20,width:400,height:480}),
    dispatchEvent(e){ if(e.type==="wheel" && e.deltaY<0)this.dataset.following="false" },
  }));
  env.WheelEvent=env.KeyboardEvent;
  env.requestAnimationFrame=fn=>queueMicrotask(fn);
  const task = Object.assign(element(),{dataset:{chat:"a"+"1".repeat(32)}});
  log.closest=selector=>selector==="[data-chat]"?task:null;
  const rows = Array.from({length:6},(_,i)=>{
    const row = Object.assign(element("s7-answer-0"+i),{dataset:{row:String(3+i)},offset:i*240});
    const body = Object.assign(element("s7-answer-0"+i),{innerText:"s7-answer-0"+i});
    row.querySelector=()=>body;
    row.contains=hit=>hit===body;
    body.checkVisibility=row.checkVisibility=()=>!row.hidden;
    body.getBoundingClientRect=row.getBoundingClientRect=()=>({
      top:120+row.offset-log.scrollTop, bottom:360+row.offset-log.scrollTop, width:360,left:40,height:240
    });
    return row;
  });
  doc.elementFromPoint=(_,y)=>rows.find(row=>{
    const rect=row.getBoundingClientRect();
    return y>=rect.top && y<rect.bottom;
  })?.querySelector("[data-row-text]");
  const selector='article[data-row][aria-label="s7 chat"]';
  put(selector,rows);
  const queue = Object.assign(element("전송 예약 1개"), { hasAttribute:name=>name==="data-folded" });
  const editor = put('[contenteditable="true"][aria-label="에이전트에게 보낼 지시"]', element());
  env.ClipboardEvent=env.Event;
  env.DataTransfer=class {setData(type,text){assert.equal(type,"text/plain");this.text=text}};
  editor.dispatchEvent=e=>{assert.equal(e.type,"paste");editor.textContent=e.clipboardData.text};
  put('button[type="submit"]', [element("전송 예약 Ctrl+Enter",()=>put("[data-queue]",queue))]);
  let refusals = 0;
  const folded=Object.assign(element("전송 예약 1개",()=>assert.fail("hidden fold")), {getClientRects:()=>[]});
  put("button", [folded,element("시작"),element("거절",()=>{
    refusals++;
    log.textContent=Array.from({length:6},(_,i)=>"s7-answer-0"+i).join(" ");
  }),element("예약 멈추기",()=>{queue.textContent+=" 보낼 지시를 멈췄습니다"})]);
  for(const step of ["chatStart","chatReserve","chatEnd"]) assert.equal(await main.call(step),"checked",step);
  const returned="checked/"+task.dataset.chat;
  assert.equal(await main.call("chatReturn"),returned);
  assert.equal(refusals,1);
  rows[2].hidden=true;
  assert.notEqual(await main.call("chatReturn"),returned,"one answer hidden during restoration");
  rows[2].hidden=false;
  put(selector,[element(log.textContent)]);
  assert.notEqual(await main.call("chatReturn"),returned,"all answers collapsed into one row");
  put(selector,rows.toReversed());
  assert.notEqual(await main.call("chatReturn"),returned,"reordered");
  put(selector,rows);
  const before=log.scrollTop;
  assert.ok(before>0 && before<log.scrollHeight-log.clientHeight);
  log.scrollTop+=2;
  assert.notEqual(await main.call("chatReturn"),returned,"moved");
  log.scrollTop=before;
  rows[2].offset+=5;
  assert.notEqual(await main.call("chatReturn"),returned,"layout changed without scrolling");
  rows[2].offset-=5;
  log.scrollHeight=log.clientHeight;
  assert.notEqual(await main.call("chatReturn"),returned,"not scrollable");
}
