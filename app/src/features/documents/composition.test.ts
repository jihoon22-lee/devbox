import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { Decoration, EditorView, showPanel, WidgetType } from "@codemirror/view";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { composing, heldSinceComposing, watchComposition, whenQuiet } from "./composition";

let view: EditorView;
/** A field of a block or a panel stands for a table cell: it is inside the editor and not its text. */
const inner = showPanel.of(() => ({ dom: document.createElement("input") }));
const state = (extensions: Extension = [watchComposition, inner]) => EditorState.create({ doc: "글", extensions });
const cell = () => view.dom.querySelector("input") as HTMLElement;

beforeEach(() => {
  vi.useFakeTimers();
  view = new EditorView({ parent: document.body, state: state() });
});
afterEach(() => {
  view.destroy();
  vi.useRealTimers();
});

const at = (type: "compositionstart" | "compositionend", target = view.contentDOM) =>
  target.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
function key(type: "keydown" | "keyup", code: string, how: "composing" | "plain" = "plain", target = view.contentDOM) {
  target.dispatchEvent(
    new KeyboardEvent(type, {
      bubbles: true,
      code,
      isComposing: how === "composing",
      keyCode: how === "composing" ? 229 : 13,
    }),
  );
}

test("an Enter the input method swallows is held until its release", () => {
  at("compositionstart");
  key("keydown", "Enter", "composing");
  expect(heldSinceComposing(view)).toBe(true);
  at("compositionend");
  expect(heldSinceComposing(view)).toBe(true);
  key("keyup", "Enter");
  expect(heldSinceComposing(view)).toBe(false);
  key("keydown", "Enter");
  expect(heldSinceComposing(view)).toBe(false);
});

test("an Enter that comes once more after the composition is still the same press", () => {
  at("compositionstart");
  key("keydown", "Enter", "composing");
  at("compositionend");
  key("keydown", "Enter");
  expect(heldSinceComposing(view)).toBe(true);
  key("keyup", "Enter");
  key("keydown", "Enter");
  expect(heldSinceComposing(view)).toBe(false);
});

test("an Enter that comes only after the composition is a press of its own", () => {
  at("compositionstart");
  key("keydown", "KeyR", "composing");
  key("keyup", "KeyR", "composing");
  at("compositionend");
  key("keydown", "Enter");
  expect(heldSinceComposing(view)).toBe(false);
});

test("the first key of a composition counts, and another key lets go of one whose release was lost", () => {
  // Chromium sends the key before `compositionstart`: only its code 229 tells.
  view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, code: "KeyR", keyCode: 229 }));
  expect(heldSinceComposing(view)).toBe(true);
  key("keydown", "Enter");
  expect(heldSinceComposing(view)).toBe(false);
});

test("a release of another key lets go of nothing", () => {
  key("keydown", "KeyR", "composing");
  key("keydown", "Enter", "composing");
  key("keyup", "KeyR", "composing");
  expect(heldSinceComposing(view)).toBe(true);
});

test("a field inside the editor composes too", () => {
  const run = vi.fn();
  at("compositionstart", cell());
  key("keydown", "Enter", "composing", cell());
  expect(composing(view)).toBe(true);
  expect(view.composing).toBe(false);
  expect(heldSinceComposing(view)).toBe(true);
  whenQuiet(view, run);
  at("compositionend", cell());
  expect(composing(view)).toBe(false);
  vi.runAllTimers();
  expect(run).toHaveBeenCalledTimes(1);
});

test("a field that is taken away while it is composed in holds nothing up", async () => {
  const run = vi.fn();
  at("compositionstart", cell());
  key("keydown", "KeyR", "composing", cell());
  whenQuiet(view, run);
  cell().remove();
  expect(composing(view)).toBe(false);
  view.dispatch({ changes: { from: 0, insert: "새 " } });
  await Promise.resolve();
  key("keyup", "KeyR");
  vi.advanceTimersByTime(0);
  expect(run).toHaveBeenCalledTimes(1);
});

test("a locked outer document leaves composition in an editable widget alone", async () => {
  class Input extends WidgetType {
    toDOM() {
      return document.createElement("input");
    }
  }
  const widget = EditorView.decorations.of(Decoration.set(Decoration.widget({ widget: new Input() }).range(0)));
  view.setState(state([watchComposition, widget, EditorView.editable.of(false)]));
  const run = vi.fn();
  at("compositionstart", cell());
  whenQuiet(view, run);
  view.dispatch({});
  await Promise.resolve();
  vi.runAllTimers();
  expect(composing(view)).toBe(true);
  expect(run).not.toHaveBeenCalled();
  at("compositionend", cell());
  vi.runAllTimers();
  expect(run).toHaveBeenCalledOnce();
});

test("a field that CodeMirror takes away while it is composed in holds nothing up", async () => {
  class Cell extends WidgetType {
    toDOM() {
      return document.createElement("input");
    }
  }
  const drawn = new Compartment();
  const cells = EditorView.decorations.of(Decoration.set(Decoration.widget({ widget: new Cell() }).range(0)));
  view.setState(state([watchComposition, drawn.of(cells)]));
  const run = vi.fn();
  at("compositionstart", cell());
  whenQuiet(view, run);
  view.dispatch({ effects: drawn.reconfigure([]) });
  expect(composing(view)).toBe(false);
  await Promise.resolve();
  vi.runAllTimers();
  expect(run).toHaveBeenCalledTimes(1);
});

test("what waits is called once, and not between two syllables", () => {
  const run = vi.fn();
  whenQuiet(view, run);
  expect(run).toHaveBeenCalledTimes(1);

  const later = vi.fn();
  at("compositionstart");
  whenQuiet(view, later);
  at("compositionend");
  const between = vi.fn();
  whenQuiet(view, between);
  at("compositionstart");
  vi.runAllTimers();
  expect(later).not.toHaveBeenCalled();
  expect(between).not.toHaveBeenCalled();
  at("compositionend");
  expect(later).not.toHaveBeenCalled();
  vi.runAllTimers();
  at("compositionstart");
  at("compositionend");
  vi.runAllTimers();
  expect(later).toHaveBeenCalledTimes(1);
  expect(between).toHaveBeenCalledTimes(1);
});

test("a queued update cannot run between the commit and preview of one held IME key", () => {
  const run = vi.fn();
  at("compositionstart");
  whenQuiet(view, run);
  key("keydown", "KeyS", "composing");
  at("compositionend");
  // Chromium may service a timer before delivering the next compositionstart.
  vi.advanceTimersByTime(5);
  expect(run).not.toHaveBeenCalled();
  at("compositionstart");
  key("keyup", "KeyS");
  vi.runAllTimers();
  expect(run).not.toHaveBeenCalled();
  at("compositionend");
  vi.advanceTimersByTime(0);
  expect(run).toHaveBeenCalledOnce();
});

test("an IME key releases pending work on keyup even if the next preview never starts", () => {
  const run = vi.fn();
  at("compositionstart");
  key("keydown", "KeyR", "composing");
  whenQuiet(view, run);
  at("compositionend");
  key("keyup", "KeyR");
  vi.advanceTimersByTime(0);
  expect(run).toHaveBeenCalledOnce();
});

test("losing the release cannot hold pending work indefinitely", () => {
  const run = vi.fn();
  at("compositionstart");
  key("keydown", "KeyR", "composing");
  whenQuiet(view, run);
  at("compositionend");
  vi.advanceTimersByTime(50);
  expect(run).toHaveBeenCalledOnce();
  key("keyup", "KeyR");
  vi.runAllTimers();
  expect(run).toHaveBeenCalledOnce();
});

test("the function returned takes the call back", () => {
  const run = vi.fn();
  const dropped = vi.fn();
  at("compositionstart");
  whenQuiet(view, run, dropped)();
  at("compositionend");
  vi.runAllTimers();
  expect(run).not.toHaveBeenCalled();
  expect(dropped).not.toHaveBeenCalled();
});

test.each([
  ["the editor shows another document", () => view.setState(state())],
  ["the editor shows nothing", () => view.setState(EditorState.create())],
  ["the editor is gone", () => view.destroy()],
])("nothing is called when %s", async (_, leave) => {
  const run = vi.fn();
  const dropped = vi.fn();
  at("compositionstart");
  whenQuiet(view, run, dropped);
  leave();
  await Promise.resolve();
  vi.runAllTimers();
  expect(run).not.toHaveBeenCalled();
  expect(dropped).toHaveBeenCalledTimes(1);
  expect(composing(view)).toBe(false);
});

test("an editor that is built again with the same document still calls", async () => {
  const run = vi.fn();
  const dropped = vi.fn();
  at("compositionstart");
  whenQuiet(view, run, dropped);
  view.setState(view.state.update({ changes: { from: 1, insert: "자" } }).state);
  await Promise.resolve();
  vi.runAllTimers();
  expect(run).toHaveBeenCalledTimes(1);
  expect(dropped).not.toHaveBeenCalled();
});

test("a composition that begins as soon as a state is shown goes on", async () => {
  view.setState(state());
  at("compositionstart");
  await Promise.resolve();
  expect(composing(view)).toBe(true);
});

test("a composition that the browser drops with the lock of the text ends for everyone", async () => {
  const locked = new Compartment();
  view.setState(state([watchComposition, inner, locked.of([])]));
  const lock = (on: boolean) => view.dispatch({ effects: locked.reconfigure(EditorView.editable.of(!on)) });
  const ends = vi.fn();
  document.addEventListener("compositionend", ends);
  try {
    // CodeMirror counts from the second change of a composition on.
    at("compositionstart");
    view.contentDOM.dispatchEvent(new CompositionEvent("compositionupdate", { bubbles: true }));
    const run = vi.fn();
    whenQuiet(view, run);
    lock(true);
    await Promise.resolve();
    expect(composing(view)).toBe(false);
    expect(view.compositionStarted).toBe(false);
    expect(ends).toHaveBeenCalledTimes(1);
    vi.runAllTimers();
    expect(run).toHaveBeenCalledTimes(1);

    // A field of a panel is still open for writing.
    lock(false);
    at("compositionstart", cell());
    lock(true);
    await Promise.resolve();
    expect(composing(view)).toBe(true);
    expect(ends).toHaveBeenCalledTimes(1);
  } finally {
    document.removeEventListener("compositionend", ends);
  }
});

test("an editor without the watch is always quiet", () => {
  view.setState(state([]));
  const bare = new EditorView({ state: state([]) });
  const run = vi.fn();
  whenQuiet(bare, run);
  expect(run).toHaveBeenCalledTimes(1);
  expect(composing(bare)).toBe(false);
  expect(heldSinceComposing(bare)).toBe(false);
  bare.destroy();
});
