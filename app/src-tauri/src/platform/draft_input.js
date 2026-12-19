// Document-start code for one instrumented accept launch. Never read keystrokes, coordinates or input data.
(binding => {
  const origin = location.origin;
  if (window !== window.top || !["http://tauri.localhost", "https://tauri.localhost"].includes(origin)) return;
  const label = window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
  const routes = new Map([
    ["main", ["m", "/"]],
    ["popout-capture-main", ["c", "/popout/capture"]],
    ["popout-note-73372d64726166742e6d64", ["n", "/popout/note/s7-draft.md"]],
  ]);
  const [id, path] = routes.get(label) ?? [];
  const interrupted = "s7.draft.interrupted";
  const ready = "s7.draft.ready.";
  let failure, channel, pending, root;
  function stop(reason) {
    if (!failure) {
      failure = reason;
      try { localStorage.setItem(interrupted, "1") } catch {}
      try { channel?.postMessage(false) } catch {}
      pending?.finish(false);
    }
    return failure;
  }

  if (!id || window.__TAURI_INTERNALS__.metadata.currentWebview?.label !== label ||
      location.href !== origin + path || document.readyState !== "loading" || document.documentElement ||
      document.referrer || window.opener || window.length !== 0 || "__s7DraftInput" in window) return stop("state");

  // A peer can ask after parsing but before deferred scripts let DOMContentLoaded fire.
  // Bind the first root independently of that event, then require both to survive.
  const page = document;
  let loaded = false;
  function sameDocument() {
    if (document !== page) return false;
    root ??= page.documentElement;
    if (root !== page.documentElement) return false;
    if (page.readyState === "loading") return !loaded;
    return !!root && (page.readyState === "interactive" || (loaded && page.readyState === "complete"));
  }

  // A late listener alone cannot exclude earlier input. Require Event Timing evidence from the
  // beginning of this document as well, including every activation-triggering event.
  const counted = [
    "keydown", "keyup", "keypress", "mousedown", "mouseup", "pointerdown", "pointerup", "pointercancel",
    "touchstart", "touchend", "touchcancel", "click", "auxclick", "dblclick", "contextmenu",
    "beforeinput", "input", "compositionstart", "dragstart", "drop",
  ];
  try {
    const input = event => { if (event.isTrusted !== false) stop("interrupted") };
    for (const name of [...counted, "compositionupdate", "compositionend", "change", "paste", "copy", "cut", "wheel",
                        "dragenter", "dragover", "dragend"]) {
      window.addEventListener(name, input, true);
    }
    for (const name of ["beforeunload", "pagehide", "freeze"]) {
      window.addEventListener(name, () => stop("state"), true);
    }
    window.addEventListener("DOMContentLoaded", () => {
      if (loaded) return stop("state");
      loaded = true;
      if (!sameDocument()) stop("state");
    }, true);
    // Child input would escape our listeners. A frame can be removed before observer delivery.
    const hasFrame = node => node.nodeType === 1 &&
      (node.localName === "iframe" || node.localName === "frame" || node.querySelector("iframe,frame"));
    new MutationObserver(records => {
      try {
        if (window.length || !sameDocument() || records.some(r =>
          (r.target === page && [...r.removedNodes].some(node => node.nodeType === 1)) ||
          [...r.addedNodes, ...r.removedNodes].some(hasFrame))) stop("state");
      } catch { stop("state") }
    }).observe(document, { childList: true, subtree: true });
    window.addEventListener("storage", event => {
      if (event.key === null || event.key === interrupted ||
          (event.key.startsWith(ready) && (event.oldValue !== null || event.newValue !== "1"))) stop("interrupted");
    }, true);
  } catch { return stop("state") }

  const navigation = performance.getEntriesByType("navigation");
  const activation = navigator.userActivation;
  const counts = performance.eventCounts;
  const readCount = counts?.get;
  let activated = false;
  function inspect(request, expected) {
    if (failure) return failure;
    if (request !== binding || expected !== label || !sameDocument() || window.length !== 0 ||
        window.closed || window.top !== window || location.origin !== origin ||
        window.__TAURI_INTERNALS__?.metadata?.currentWindow?.label !== label ||
        window.__TAURI_INTERNALS__?.metadata?.currentWebview?.label !== label) return stop("state");
    try {
      const active = activation?.hasBeenActive;
      if (typeof active !== "boolean" || (activated && !active) || activation !== navigator.userActivation ||
          counts !== performance.eventCounts || !readCount || counts.get !== readCount ||
          !counted.every(name => readCount.call(counts, name) === 0)) return stop("activation");
      activated = active;
    } catch { return stop("activation") }
    try {
      if (localStorage.getItem(interrupted) !== null) return stop("interrupted");
      if (localStorage.getItem(ready + id) !== "1") return stop("storage");
    } catch { return stop("storage") }
    return "checked";
  }

  // Require a fresh answer from each other document. A stale storage bit cannot vouch for a
  // missing renderer or one that could not publish an interruption. Never retry a failed check.
  inspect.peers = async (request, expected, withNote) => {
    if (inspect(request, expected) !== "checked" || pending) return false;
    const waiting = new Set(withNote ? ["m", "c", "n"] : ["m", "c"]);
    waiting.delete(id);
    return new Promise(resolve => {
      const nonce = crypto.getRandomValues(new Uint32Array(4)).join(".");
      const timer = setTimeout(() => stop("state"), 2000);
      pending = { nonce, waiting, finish(ok) { clearTimeout(timer); pending = null; resolve(ok) } };
      try { channel.postMessage({ ask: nonce }) } catch { stop("state") }
    });
  };
  Object.defineProperty(window, "__s7DraftInput", { value: Object.freeze(inspect) });
  if (navigation.length !== 1 || navigation[0].type !== "navigate") return stop("state");
  if (activation?.hasBeenActive !== false) return stop("activation");
  try {
    channel = new BroadcastChannel("s7.draft." + binding);
    channel.onmessageerror = () => stop("state");
    channel.onmessage = ({ data }) => {
      if (data === false) return stop("interrupted");
      if (typeof data?.ask === "string") {
        if (inspect(binding, label) === "checked") channel.postMessage({ ok: data.ask, id });
      } else if (pending && data?.ok === pending.nonce) {
        pending.waiting.delete(data.id);
        if (!pending.waiting.size) pending.finish(true);
      }
    };
  } catch { return stop("state") }
  try {
    if (localStorage.getItem(interrupted) !== null) return stop("interrupted");
    if (localStorage.getItem(ready + id) !== null) return stop("state");
    localStorage.setItem(ready + id, "1");
  } catch { return stop("storage") }
  inspect(binding, label);
})
