import type { Terminal } from "@xterm/xterm";
import { SHIFT_ENTER } from "./keys";
import type { TerminalLink } from "./link";

interface Origin {
  target: object | undefined;
  offset: number;
  process: boolean;
  /** Unsent text, retained across blur and cleared on delivery. */
  text?: string;
  next?: Origin;
  handled?: boolean;
  cleared?: boolean;
}

/** Preserve the attachment that owned each IME operation, including a missing attachment. */
export function guardIme(term: Terminal, host: HTMLElement, link: TerminalLink, warnUnsent: () => void) {
  const area = term.textarea;
  if (!area) return;
  // DOM compositionend can still follow a synchronous xterm keydown flush.
  let started: Origin | undefined;
  let composing: Origin | undefined;
  let ending: Origin | undefined;
  let immediate: Origin | undefined;
  let deferred: Origin | undefined;
  let submitting = false;
  let blockSubmit = false;
  let direct = false;
  let confirmation: { origin: Origin; text: string } | undefined;
  let held = "";
  let emptyLater = false;
  let warnedOnSuspend = false;
  const unsent = (origin?: Origin) =>
    origin && !origin.handled && !origin.cleared && (origin.text ?? area.value.slice(origin.offset));
  const pending = new Set<Origin>();
  const queued = new WeakMap<Event, Origin>();
  const timers = new Set<ReturnType<typeof setTimeout>>();
  const next = (fn: () => void) => {
    const timer = setTimeout(() => {
      timers.delete(timer);
      fn();
    }, 0);
    timers.add(timer);
  };

  // xterm 6 queues a zero-delay callback during compositionend or a standalone
  // 229. Queue markers either side of its listener, not around the whole turn.
  const before = (event: Event, origin: Origin) => {
    pending.add(origin);
    queued.set(event, origin);
    next(() => {
      deferred = origin;
    });
  };
  const after = (event: Event) => {
    immediate = undefined;
    blockSubmit = false;
    const origin = queued.get(event);
    if (!origin) return;
    next(() => {
      deferred = undefined;
      // Disabled stdin suppresses xterm's onData. Report the previous writer's
      // pending edit once, without spending the next attachment's warning.
      if (origin.target && term.options.disableStdin && !warnedOnSuspend && unsent(origin)) {
        warnedOnSuspend = true;
        warnUnsent();
      }
      pending.delete(origin);
      if (ending === origin) ending = undefined;
      // Never under a composition in progress: its offsets count the held text.
      if (emptyLater && !pending.size && !started) {
        emptyLater = false;
        area.value = "";
      }
    });
  };

  const begin = (process = false) => {
    const target = link.inputTarget;
    const origin: Origin = { target, offset: area.value.length, process };
    // xterm may combine an old commit and a new IME character in one onData.
    // Two standalone 229s each have their own callback.
    for (const prior of pending) {
      if (prior.target === target || prior.next || !target) continue;
      if (prior.offset !== origin.offset) link.inputDropped();
      prior.next = origin;
    }
    return origin;
  };
  const start = (event: CompositionEvent) => {
    if (event.target !== area) return;
    confirmation = undefined;
    started = begin();
    composing = started;
  };
  const update = (event: CompositionEvent) => {
    resetConfirmation();
    if (composing) composing.text = event.data;
  };
  const end = (event: CompositionEvent) => {
    if (event.target !== area) return;
    ending = started ?? begin();
    ending.text = event.data;
    if (confirmation?.origin !== ending || confirmation.text !== event.data) confirmation = undefined;
    started = undefined;
    composing = undefined;
    before(event, ending);
  };
  const resetConfirmation = () => {
    confirmation = undefined;
  };
  // Chromium reports the accepted composition via input before xterm's end
  // offset catches up. Trust only a current native edit, for this one turn.
  const confirm = (event: Event) => {
    resetConfirmation();
    if (!event.isTrusted || !composing?.target || composing.target !== link.inputTarget || pending.size) return;
    const edit = event as InputEvent;
    if (edit.inputType !== "insertCompositionText" || !edit.data || /\p{Cc}/u.test(edit.data)) return;
    if (area.value.slice(composing.offset) !== edit.data) return;
    confirmation = { origin: composing, text: edit.data };
    next(resetConfirmation);
  };
  const key = (event: KeyboardEvent) => {
    if (event.target !== area) return;
    if (
      event.key !== "Enter" ||
      event.keyCode !== 13 ||
      event.ctrlKey ||
      event.altKey ||
      event.shiftKey ||
      event.metaKey
    )
      resetConfirmation();
    if (event.keyCode === 229) {
      if (!composing) {
        const origin = begin(!ending);
        if (!ending) before(event, origin);
      }
      return;
    }
    immediate = composing ?? ending;
    submitting = event.key === "Enter" || event.keyCode === 13;

    // Enter clears the textarea. A second, unflushed IME edit would be lost,
    // or its 229 timer would interpret that clear as a fresh backspace.
    for (const prior of pending) {
      if (prior === immediate || prior.handled) continue;
      const unresolved =
        prior.target === link.inputTarget
          ? prior.offset < (immediate?.offset ?? area.value.length)
          : !immediate && (prior.cleared || prior.offset !== area.value.length);
      if (unresolved) blockSubmit = true;
    }
  };
  // xterm empties the textarea on blur, before its queued send has read it: a
  // composed syllable would be lost and a 229 callback would read a backspace.
  // Hold the value across xterm's handler and empty it after the last callback.
  const hold = (event: Event) => {
    if (event.target === area) held = area.value;
  };
  const restore = () => {
    if (!pending.size) return;
    area.value = held;
    emptyLater = true;
  };
  const typed = term.onKey(() => {
    // xterm still fires onKey with disabled stdin, but no onData follows it.
    direct = !term.options.disableStdin;
    if (!direct) link.inputDropped();
  });
  host.addEventListener("compositionstart", start, true);
  host.addEventListener("compositionend", end, true);
  host.addEventListener("keydown", key, true);
  area.addEventListener("compositionupdate", update);
  area.addEventListener("input", confirm);
  area.addEventListener("compositionend", after);
  area.addEventListener("keydown", after, true);
  // Capture on the host runs before xterm's blur listener, ours on the textarea after it.
  host.addEventListener("blur", hold, true);
  area.addEventListener("blur", restore);
  return {
    attached(live = true) {
      resetConfirmation();
      if (!live) return;
      warnedOnSuspend = false;
      // Screen-reader mode leaves typed text here across reset(). Keep active
      // native edits and nonzero offsets until their callbacks have finished.
      const clear = !started && [...pending].every((origin) => origin.offset === 0);
      for (const prior of pending) {
        // A paste or a new composition can suppress xterm's callback entirely.
        if (prior.offset !== area.value.length) {
          prior.cleared = clear;
          link.inputDropped();
        }
      }
      if (clear) area.value = "";
    },
    input(data: string, writing: boolean) {
      // Public onKey precedes the key's own data, after any composition flush.
      const fromKey = direct;
      direct = false;
      const shortcut = submitting && data === SHIFT_ENTER;
      // Ctrl+M and Ctrl+J submit just like Enter. Keep interrupt, tab,
      // escape and ordinary input independent from a rejected composition.
      if (blockSubmit && (shortcut || (fromKey && /[\r\n]/.test(data)))) {
        for (const prior of pending) prior.handled = true;
        return link.inputDropped("composition");
      }
      if (fromKey) return link.input(data);
      const origin = immediate ?? deferred;
      const target = link.inputTarget;
      // A reply parsed after FIN belongs to the old stream. A real key
      // (above) or a composition (below) still owns its warning.
      if (!origin && !target && writing) return;
      if (!origin) return link.input(data);
      // The custom Shift+Enter handler bypasses xterm's composition helper.
      if (immediate && !shortcut) {
        composing = undefined;
        ending = undefined;
        immediate = undefined;
        const current = area.value.slice(origin.offset);
        const edit = confirmation;
        resetConfirmation();
        // A later DOM compositionend may still ask xterm to flush this edit.
        origin.handled = true;
        if ((blockSubmit && submitting) || (!current && !data && !origin.cleared)) return;
        // A fast Enter can flush from an obsolete compositionupdate end index.
        // An uncertain line must not be submitted or rebuilt from the textarea.
        if (target && origin.target === target) {
          if (current === data) return link.input(data);
          if (submitting && edit?.origin === origin && edit.text === current) return link.input(edit.text);
        }
        blockSubmit = true;
        return link.inputDropped(target && origin.target === target ? "composition" : "connection");
      }
      const value = area.value;
      // A composition callback emits a substring. An empty-to-empty 229
      // emits nothing. Leave unrelated direct keys, pastes and replies alone.
      if (origin === deferred) {
        if ((!origin.process && !value.includes(data)) || (!value && !origin.offset && data)) return link.input(data);
        if (origin.handled) return;
        // A take may arrive before the cleanup timer. Only retire the text
        // used for warnings: an independent onData can precede the IME's own.
        if (origin.target === target && data && data === value.slice(origin.offset, composing?.offset))
          origin.text = "";
      }
      if (origin.target === target) return link.input(data);
      if (
        origin === deferred &&
        target &&
        origin.next?.target === target &&
        !origin.next.process &&
        !origin.next.handled
      ) {
        const fresh = value.slice(origin.next.offset, composing?.offset);
        if (fresh && data.endsWith(fresh)) {
          origin.next.handled = true;
          if (data.length !== fresh.length) link.inputDropped();
          return link.input(data.slice(-fresh.length));
        }
      }
      link.inputDropped();
    },
    /** True when composed text was still waiting to be sent. */
    dispose() {
      const dropped = !warnedOnSuspend && [composing, ...pending].some(unsent);
      resetConfirmation();
      typed.dispose();
      host.removeEventListener("compositionstart", start, true);
      host.removeEventListener("compositionend", end, true);
      host.removeEventListener("keydown", key, true);
      area.removeEventListener("compositionupdate", update);
      area.removeEventListener("input", confirm);
      area.removeEventListener("compositionend", after);
      area.removeEventListener("keydown", after, true);
      host.removeEventListener("blur", hold, true);
      area.removeEventListener("blur", restore);
      for (const timer of timers) clearTimeout(timer);
      return dropped;
    },
  };
}
