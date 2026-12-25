import type { EditorState } from "@codemirror/state";
import { Decoration, type EditorView, runScopeHandlers } from "@codemirror/view";
import { composing, heldSinceComposing } from "../../../documents/composition";
import { closedAt, type Drawer } from "../blocks";
import { noteHost, on, SafeWidget, soon, whenReleased } from "../guard";
import { bindFocus, held, heldElement, hold, remember, unbindFocus } from "../held";
import { body, fence } from "./code";

function idOf(source: string): string | null {
  try {
    const id = JSON.parse(source)?.id;
    return typeof id === "string" ? id : null;
  } catch {
    return null;
  }
}

const controls = "button,input,textarea,select,a[href],[tabindex],[contenteditable=true]";
function stops(root: HTMLElement) {
  return Array.from(root.querySelectorAll<HTMLElement>(controls)).filter(
    (el) =>
      el.tabIndex >= 0 &&
      !el.matches(":disabled") &&
      !el.closest("[inert]") &&
      el.getClientRects().length &&
      getComputedStyle(el).visibility === "visible",
  );
}

// The host moves between wrappers. Returning to an input must not jump to the selected row.
const inputs = new WeakMap<HTMLElement, HTMLElement>();
function focus(dom: HTMLElement, reveal = true) {
  const host = dom.querySelector<HTMLElement>("[data-database-host]");
  const input = !reveal && host ? inputs.get(host) : undefined;
  const target =
    (input && host?.contains(input) && !input.matches(":disabled") ? input : undefined) ??
    dom.querySelector<HTMLElement>('[role="gridcell"][aria-selected="true"]') ??
    dom.querySelector<HTMLElement>('[data-board-card] button[tabindex="0"]') ??
    dom.querySelector<HTMLElement>("[data-database-host] button") ??
    dom.querySelector<HTMLElement>(".cm-note-definition:not([hidden]) button") ??
    dom;
  target.focus({ preventScroll: true });
  // Returning from the reader must not scroll back to the selected row.
  if (reveal) target.scrollIntoView?.({ block: "nearest", inline: "nearest" });
}

function forward(view: EditorView, event: KeyboardEvent) {
  const { key, altKey, shiftKey, ctrlKey, metaKey } = event;
  const mod = ctrlKey || metaKey;
  const block = (altKey && !mod && /^Arrow(Up|Down)$/.test(key)) || (!altKey && mod && shiftKey && /^k$/i.test(key));
  const editor = !altKey && (mod ? /^[sfg]$/i.test(key) : key === "F3");
  if (
    !editor &&
    (!block ||
      (event.target as HTMLElement).closest(
        "input,textarea,select,[contenteditable=true]:not(.cm-content),[role=menu]",
      ))
  )
    return;
  event.preventDefault();
  event.stopPropagation();
  runScopeHandlers(view, event, "editor");
}

function exit(view: EditorView, dom: HTMLElement, event: KeyboardEvent) {
  const { key, shiftKey } = event;
  if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || (key !== "Escape" && key !== "Tab"))
    return;
  const block = closedAt(view.state, view.posAtDOM(dom));
  if (!block) return;
  const { from, to } = block;
  const after = to < view.state.doc.length ? to + 1 : undefined;
  const before = from > 0 ? from - 1 : undefined;
  let anchor = after ?? before ?? from;
  if (key === "Tab") {
    const target = event.target as HTMLElement;
    const direction = shiftKey ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING;
    if (target !== dom && stops(dom).some((el) => target.compareDocumentPosition(el) & direction)) return;
    const line = shiftKey ? before : after;
    if (line === undefined) {
      const outside = stops(document.body).filter(
        (el) =>
          !view.dom.contains(el) &&
          !!(
            view.dom.compareDocumentPosition(el) &
            (shiftKey ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING)
          ),
      );
      const next = shiftKey ? outside.at(-1) : outside[0];
      if (next) {
        event.preventDefault();
        next.focus();
      }
      view.dispatch({ effects: hold.of(null) });
      return;
    }
    anchor = line;
  }
  event.preventDefault();
  event.stopPropagation();
  view.focus();
  view.dispatch({ selection: { anchor }, scrollIntoView: true, userEvent: "select" });
}

interface Mount {
  view: EditorView;
  show(offset: number | undefined): void;
  release(): void;
}
const mounts = new WeakMap<HTMLElement, Mount>();
function mount(view: EditorView, dom: HTMLElement) {
  const host = view.state.facet(noteHost);
  const notice = document.createElement("div");
  notice.className = "cm-note-definition";
  const text = document.createElement("span");
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = "원문에서 보기";
  notice.append(text, " ", button);
  const box = document.createElement("div");
  dom.append(notice, box);
  let found: number | undefined;
  let waiting = false;
  function show(offset: number | undefined) {
    found = offset;
    dom.toggleAttribute("data-found", found !== undefined);
    notice.hidden = !waiting && found === undefined;
    text.textContent = waiting ? "이 페이지에 데이터베이스 블록이 둘 이상 있습니다." : "찾은 글이 정의 안에 있습니다.";
  }
  const release = host?.database.claim(box, "editor", (value) => {
    waiting = value;
    show(found);
  });
  const resize = typeof ResizeObserver !== "undefined" ? new ResizeObserver(() => view.requestMeasure()) : undefined;
  resize?.observe(dom);
  const rememberInput = on<FocusEvent>(view, dom, "focusin", (event) => {
    const box = host?.database.host;
    const target = event.target;
    if (!box || !(target instanceof HTMLElement) || !box.contains(target)) return;
    if (target.matches("input,textarea,select,[contenteditable=true]")) inputs.set(box, target);
    else inputs.delete(box);
  });
  bindFocus(
    view,
    dom,
    () => {
      const from = view.posAtDOM(dom);
      return { from, at: from };
    },
    () => focus(dom, false),
  );
  function key(event: KeyboardEvent, run: () => void) {
    if (!event.isComposing && event.keyCode !== 229 && !composing(view) && !heldSinceComposing(view)) run();
  }
  const off = [
    rememberInput,
    // Focusing the notice must not collapse the search match that it opens.
    on(view, button, "focusin", (event) => event.stopPropagation()),
    on(view, button, "mousedown", (event) => event.preventDefault()),
    on(view, button, "click", () => host?.source(view.posAtDOM(dom) + (found ?? 0))),
    on<KeyboardEvent>(view, dom, "keydown", (event) => key(event, () => forward(view, event)), true),
    on<KeyboardEvent>(view, dom, "keydown", (event) => key(event, () => exit(view, dom, event))),
    on<MouseEvent>(view, dom, "mousedown", (event) => {
      if (event.button !== 0 || composing(view) || (event.target as Element).closest(controls) !== dom) return;
      event.preventDefault();
      whenReleased(view, (up) => {
        if (
          up.type === "mouseup" &&
          Math.hypot(up.clientX - event.clientX, up.clientY - event.clientY) <= 4 &&
          dom.isConnected &&
          !composing(view)
        )
          focus(dom);
      });
    }),
  ];
  mounts.set(dom, {
    view,
    show,
    release() {
      unbindFocus(dom);
      resize?.disconnect();
      for (const stop of off) stop();
      release?.();
      mounts.delete(dom);
    },
  });
}

export class DatabaseBox extends SafeWidget {
  override readonly block = true;
  constructor(
    readonly id: string | null,
    readonly source: string,
    readonly focused: boolean,
    readonly found?: number,
  ) {
    super();
  }
  same(other: this) {
    return other.source === this.source && other.focused === this.focused && other.found === this.found;
  }
  draw(view: EditorView) {
    const previous = this.focused && heldElement(view);
    if (previous && this.redraw(previous, view)) return previous;
    const dom = document.createElement("div");
    dom.className = "cm-note-database";
    dom.tabIndex = -1;
    mount(view, dom);
    this.redraw(dom, view);
    return dom;
  }
  override redraw(dom: HTMLElement, view: EditorView) {
    const current = mounts.get(dom);
    if (!current || current.view !== view) return false;
    current.show(this.found);
    if (this.focused) {
      remember(view, dom);
      soon(view, () => {
        if (dom === heldElement(view) && document.activeElement === document.body && !composing(view))
          focus(dom, false);
      });
    }
    return true;
  }
  override owns() {
    return true;
  }
  override gone(dom: HTMLElement) {
    const current = mounts.get(dom);
    // Moving a held block draws the same element before the old widget is destroyed.
    if (current)
      soon(current.view, () => {
        if (!dom.isConnected) current.release();
      });
  }
}

function at(view: EditorView, from: number) {
  return Array.from(view.contentDOM.querySelectorAll<HTMLElement>(".cm-note-database")).find(
    (el) => view.posAtDOM(el) === from,
  );
}
export function databaseRange(state: EditorState, from: number, to: number, source: string, id: string | null) {
  const focused = state.field(held, false)?.from === from;
  const pos = state.selection.ranges.flatMap((r) => [r.head, r.anchor]).find((at) => from < at && at < to);
  const widget = new DatabaseBox(id, source, focused, pos === undefined ? undefined : pos - from);
  return Decoration.replace({ block: true, widget }).range(from, to);
}

export const database: Drawer = {
  closed: () => true,
  enter(view, from) {
    if (composing(view)) return false;
    const dom = at(view, from);
    if (dom) focus(dom);
    else {
      soon(view, () => {
        const now = at(view, from);
        if (now && view.state.field(held, false)?.from === from && !composing(view)) focus(now);
      });
      view.dispatch({ selection: { anchor: from }, effects: hold.of({ from, at: from }), scrollIntoView: true });
    }
    return true;
  },
  draw(state, seen) {
    const { name, from, to } = seen;
    if (name !== "FencedCode" || fence(seen) !== "database") return null;
    const source = body(seen.text);
    return [databaseRange(state, from, to, source, idOf(source))];
  },
};
