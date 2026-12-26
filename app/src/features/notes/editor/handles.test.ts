import { defaultKeymap, deleteCharBackward, history, isolateHistory, undo } from "@codemirror/commands";
import { forceParsing } from "@codemirror/language";
import { Compartment, EditorState } from "@codemirror/state";
import { EditorView, keymap } from "@codemirror/view";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { MenuItem } from "../../../ui";
import { watchComposition } from "../../documents/composition";
import { moveTo } from "../blocks/move";
import { refusalText } from "../blocks/plan";
import { inLine, lines } from "../blocks/test-notes";
import { siblings, unitAt } from "../blocks/unit";
import { createSlot } from "../database/slot";
import { noteLanguage } from "../markdown/language";
import { blocks } from "./blocks";
import { foldAt, folding } from "./folds";
import { guard, noteHost } from "./guard";
import { handles, nearest, seams } from "./handles";
import { slash } from "./slash";

vi.mock("../blocks/move", async (real) => {
  const all = await real<typeof import("../blocks/move")>();
  return { ...all, moveTo: vi.fn(all.moveTo) };
});

// There is no layout here: each line is as high as CodeMirror guesses, and every letter is in one place.
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [new DOMRect(60, 20, 8, 14)] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect(60, 20, 8, 14) },
});

const language = await noteLanguage();
const views: EditorView[] = [];
beforeEach(() => void vi.mocked(moveTo).mockClear());
afterEach(() => {
  for (const view of views.splice(0)) view.destroy();
});

const locked = new Compartment();
function mount(note: string, { readOnly = false, parsed = true } = {}) {
  const menu = vi.fn<(at: { x: number; y: number }, items: MenuItem[]) => void>();
  const say = vi.fn();
  const leave = vi.fn();
  const sent = vi.fn();
  const tab = vi.fn(() => true);
  let docId = "note";
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc: lines(note),
      extensions: [
        watchComposition,
        guard,
        language,
        keymap.of([{ key: "Tab", run: tab }, ...defaultKeymap]),
        noteHost.of({
          database: createSlot(),
          newDatabase() {},
          source() {},
          render: async () => document.createDocumentFragment(),
          copy() {},
          docId: () => docId,
          leave,
          follow() {},
          say,
          menu,
        }),
        locked.of(EditorState.readOnly.of(readOnly)),
        history(),
        slash,
        blocks,
        handles,
      ],
    }),
    dispatchTransactions(transactions, view) {
      sent();
      view.update(transactions);
    },
  });
  views.push(view);
  if (parsed) forceParsing(view, view.state.doc.length, 5000);
  sent.mockClear();
  return {
    view,
    menu,
    say,
    leave,
    sent,
    tab,
    text: () => inLine(view.state.doc.toString()),
    other: () => void (docId = "other"),
  };
}
type Mounted = ReturnType<typeof mount>;

const handle = (view: EditorView) => view.scrollDOM.querySelector<HTMLElement>(".cm-note-handle") as HTMLElement;
const grip = (view: EditorView) => handle(view).querySelector(".cm-note-grip") as HTMLButtonElement;
const plus = (view: EditorView) => handle(view).querySelector(".cm-note-plus") as HTMLButtonElement;
const line = (view: EditorView) => handle(view).querySelector<HTMLElement>(".cm-note-drop") as HTMLElement;
const shown = async (view: EditorView) => {
  await new Promise((resolve) => requestAnimationFrame(resolve));
  return !!handle(view) && !handle(view).hidden;
};
/** Where the upper or the lower part of the line with `needle` is. */
function heightOf(view: EditorView, needle: string, part: "upper" | "lower" = "upper"): number {
  const at = view.state.doc.toString().indexOf(needle);
  if (at < 0) throw new Error(`Not in the note: ${needle}`);
  const { top, bottom } = view.lineBlockAt(at);
  return view.documentTop + (part === "upper" ? top + 1 : bottom - 1);
}
const pointer = (type: string, clientY: number, more: PointerEventInit = {}) =>
  new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, clientX: 80, clientY, ...more });
const hover = (view: EditorView, needle: string) =>
  view.contentDOM.dispatchEvent(pointer("pointermove", heightOf(view, needle)));

/** Presses the handle of the block with `needle`. */
function press({ view }: Mounted, needle: string) {
  hover(view, needle);
  grip(view).dispatchEvent(pointer("pointerdown", heightOf(view, needle), { buttons: 1 }));
}
function drag(mounted: Mounted, needle: string, to: string, part: "upper" | "lower" = "upper") {
  press(mounted, needle);
  move(mounted, to, part);
}
const move = ({ view }: Mounted, to: string, part: "upper" | "lower" = "upper") =>
  document.dispatchEvent(pointer("pointermove", heightOf(view, to, part), { buttons: 1 }));
const release = () => document.dispatchEvent(pointer("pointerup", 0));

test("the nearest boundary is found, and each side of a tie goes to the upper one", () => {
  const heights = [0, 10, 10, 40, 100];
  const at = (y: number) => nearest(heights.length, (index) => heights[index] as number, y);
  expect([-50, 4, 5, 6, 25, 26, 69, 71, 999].map(at)).toEqual([0, 0, 0, 1, 2, 3, 3, 4, 4]);
  expect(nearest(1, () => 0, 50)).toBe(0);
  const asked = vi.fn((index: number) => index * 20);
  expect(nearest(10_000, asked, 100_001)).toBe(5000);
  expect(asked.mock.calls.length).toBeLessThan(40);
});

test("the handle is beside the block under the pointer, and out of reach of keys and screen readers", async () => {
  const { view } = mount("하나⏎⏎둘⏎이어서⏎");
  expect(await shown(view)).toBe(false);
  expect(view.contentDOM.contains(handle(view))).toBe(false);
  expect(handle(view)).toHaveAttribute("aria-hidden", "true");
  expect(grip(view).tabIndex).toBe(-1);
  expect(grip(view).title).toBe("누르면 블록 메뉴, 끌면 옮기기");

  hover(view, "이어서");
  expect(await shown(view)).toBe(true);
  // On the way to it, over the blank line, and with a button held to select text.
  handle(view).dispatchEvent(pointer("pointermove", heightOf(view, "하나")));
  expect(await shown(view)).toBe(true);
  view.contentDOM.dispatchEvent(pointer("pointermove", heightOf(view, "\n둘") - 200, { buttons: 1 }));
  expect(await shown(view)).toBe(true);
  view.scrollDOM.dispatchEvent(new PointerEvent("pointerleave"));
  expect(await shown(view)).toBe(false);
});

test("a hovered line wins while the height of a drawing above it is out of date", async () => {
  const { view } = mount("위⏎⏎문단⏎⏎아래");
  const paragraph = view.contentDOM.querySelectorAll(".cm-line")[2]!;
  // The pointer reached the paragraph, but the old height still maps it to the next blank.
  paragraph.dispatchEvent(pointer("pointermove", heightOf(view, "문단", "lower") + 2));
  expect(await shown(view)).toBe(true);
  expect(grip(view).style.visibility).toBe("");
});

test("typing hides the handle until the pointer moves again", async () => {
  const { view } = mount("하나⏎⏎둘⏎");
  hover(view, "하나");
  expect(await shown(view)).toBe(true);
  view.dispatch({ changes: { from: 0, insert: "ㄱ" }, userEvent: "input.type" });
  expect(await shown(view)).toBe(false);
  hover(view, "하나");
  expect(await shown(view)).toBe(true);
});

test.each([
  ["in the front matter", "---⏎title: 가⏎---⏎글⏎", "title", {}],
  ["in a note that is only read", "하나⏎⏎둘⏎", "둘", { readOnly: true }],
  ["where nothing is parsed yet", `${"글⏎⏎".repeat(60_000)}끝⏎`, "끝", { parsed: false }],
])("there is no handle %s", async (_, note, needle, options) => {
  const { view, menu } = mount(note, options);
  hover(view, needle);
  expect(await shown(view)).toBe(false);
  grip(view)?.dispatchEvent(pointer("pointerdown", 0, { buttons: 1 }));
  release();
  expect(menu).not.toHaveBeenCalled();
});

test("on a free blank line there is only [+], and one in a block is a part of it", async () => {
  const { view, menu } = mount("하나⏎⏎- 둘⏎⏎- 셋⏎⏎```⏎코드⏎⏎끝⏎```⏎");
  hover(view, "\n- 둘");
  // Where a line without a letter is, only a browser knows.
  expect(grip(view).style.visibility).toBe("hidden");
  grip(view).dispatchEvent(pointer("pointerdown", heightOf(view, "\n- 둘"), { buttons: 1 }));
  release();
  expect(menu).not.toHaveBeenCalled();
  for (const needle of ["\n- 셋", "\n끝"]) {
    hover(view, needle);
    expect(await shown(view)).toBe(true);
    expect(grip(view).style.visibility).toBe("");
  }
});

/** The list of blocks after a press on the [+] beside the line with `needle`. */
function add({ view }: Mounted, needle: string) {
  hover(view, needle);
  plus(view).click();
  return view.dom.querySelectorAll("[role=option]").length;
}

test("[+] opens the list and writes nothing, or says why it does not", async () => {
  const mounted = mount("하나⏎⏎둘⏎");
  const { view, text, say } = mounted;
  expect(add(mounted, "하나")).toBe(18);
  expect(view.dom.querySelector("input")).toBe(document.activeElement);
  expect(plus(view).title).toBe("블록 넣기");
  expect(plus(view).tabIndex).toBe(-1);
  expect(text()).toBe("하나⏎⏎둘⏎");
  expect(say).not.toHaveBeenCalled();

  const open = mount("하나⏎⏎```⏎코드⏎");
  expect(add(open, "코드")).toBe(0);
  expect(open.say.mock.calls).toEqual([[refusalText.openFence, true]]);
});

test("[+] ends an open syllable first, and does nothing where the text has changed with it", async () => {
  const mounted = mount("하나⏎⏎둘⏎");
  const { view, say } = mounted;
  compose(mounted, true);
  expect(add(mounted, "둘")).toBe(0);
  await vi.waitFor(() => expect(view.dom.querySelectorAll("[role=option]")).toHaveLength(18));
  const other = mount("하나⏎⏎둘⏎");
  compose(other, true);
  add(other, "둘");
  other.view.dispatch({ changes: { from: 0, insert: "글" } });
  await vi.waitFor(() => expect(other.say.mock.calls).toEqual([[refusalText.changed, false]]));
  expect(other.view.dom.querySelectorAll("[role=option]")).toHaveLength(0);
  expect(say).not.toHaveBeenCalled();
});

test("a press that hardly moves opens the menu of the block and changes nothing", async () => {
  const mounted = mount("하나⏎⏎둘⏎⏎셋⏎");
  const { view, menu, sent, text } = mounted;
  press(mounted, "둘");
  const down = new MouseEvent("mousedown", { bubbles: true, cancelable: true });
  grip(view).dispatchEvent(down);
  expect(down.defaultPrevented).toBe(true);
  document.dispatchEvent(pointer("pointermove", heightOf(view, "둘") + 5, { buttons: 1 }));
  expect(menu).not.toHaveBeenCalled();
  release();
  expect(menu).toHaveBeenCalledTimes(1);
  expect(sent).not.toHaveBeenCalled();
  const items = menu.mock.calls[0]?.[1] as MenuItem[];
  items.find(({ label }) => label === "위로 옮기기")?.onSelect();
  expect(text()).toBe("둘⏎⏎하나⏎⏎셋⏎");
});

test("only the main button takes hold of the handle", () => {
  const mounted = mount("하나⏎⏎둘⏎");
  hover(mounted.view, "둘");
  grip(mounted.view).dispatchEvent(pointer("pointerdown", heightOf(mounted.view, "둘"), { button: 2, buttons: 2 }));
  release();
  expect(mounted.menu).not.toHaveBeenCalled();
});

test("a block is dropped at the line that is shown, and the cursor stays at its letter", async () => {
  const mounted = mount("하나⏎⏎둘⏎⏎셋⏎⏎넷⏎");
  const { view, text, menu } = mounted;
  view.dispatch({ selection: { anchor: 5 } });
  drag(mounted, "넷", "하나");
  await shown(view);
  expect(line(view).hidden).toBe(false);
  release();
  expect(text()).toBe("넷⏎⏎하나⏎⏎둘⏎⏎셋⏎");
  expect(view.state.sliceDoc(view.state.selection.main.head - 1).startsWith("둘")).toBe(true);
  expect(menu).not.toHaveBeenCalled();
});

// One drag to a mount: once the text has changed, CodeMirror measures it here and finds every line flat.
test.each([
  ["하나⏎⏎둘⏎⏎셋⏎", "하나", "셋", "lower", "둘⏎⏎셋⏎⏎하나⏎"],
  ["하나⏎⏎둘⏎⏎셋⏎", "하나", "셋", "upper", "둘⏎⏎하나⏎⏎셋⏎"],
  // An item stays in its list, however far it is dragged.
  ["위⏎⏎1. 가⏎2. 나⏎   - 안⏎3. 다⏎⏎아래⏎", "가", "아래", "lower", "위⏎⏎1. 나⏎   - 안⏎2. 다⏎3. 가⏎⏎아래⏎"],
  ["위⏎⏎1. 가⏎2. 나⏎   - 안⏎3. 다⏎⏎아래⏎", "안", "위", "upper", "위⏎⏎1. 가⏎2. 나⏎   - 안⏎3. 다⏎⏎아래⏎"],
  ["위⏎⏎1. 가⏎2. 나⏎   - 안⏎3. 다⏎⏎아래⏎", "다", "위", "upper", "위⏎⏎1. 다⏎2. 가⏎3. 나⏎   - 안⏎⏎아래⏎"],
] as const)("in %s, %s dragged to %s (%s)", (note, needle, to, part, want) => {
  const mounted = mount(note);
  drag(mounted, needle, to, part);
  release();
  expect(mounted.text()).toBe(want);
});

test("nothing is dropped between two blocks that are hidden, only below all of them", () => {
  const { view } = mount("글⏎⏎# 가⏎하나⏎⏎둘⏎⏎# 나⏎셋⏎");
  const { state } = view;
  const unit = unitAt(state, 0);
  const all = unit && unit !== "unread" ? siblings(state, unit) : [];
  expect(all.length).toBe(6);
  expect(seams(state, all)).toEqual([0, 1, 2, 3, 4, 5, 6]);
  view.dispatch(folding(state, foldAt(state, 3) ?? expect.fail("no fold"), true));
  // In front of the first text, of the folded heading, of the next one, of its text, and at the end.
  expect(seams(view.state, all)).toEqual([0, 1, 4, 5, 6]);
});

test("each boundary is asked for once", () => {
  const mounted = mount("하나⏎⏎둘⏎⏎셋⏎⏎넷⏎");
  press(mounted, "하나");
  for (const to of ["둘", "셋", "넷", "셋", "둘", "넷", "셋"]) move(mounted, to);
  // In front of the second, the third and the fourth block.
  expect(moveTo).toHaveBeenCalledTimes(3);
});

test("where a block cannot go there is no line, and a release there says why", async () => {
  const mounted = mount("하나⏎⏎둘⏎⏎```js⏎끝없는 코드⏎");
  const { view, say, text } = mounted;
  const before = text();
  // Its own place: nothing to say.
  drag(mounted, "하나", "하나", "lower");
  document.dispatchEvent(pointer("pointermove", heightOf(view, "하나") + 6, { buttons: 1 }));
  await shown(view);
  expect(line(view).hidden).toBe(true);
  expect(handle(view).dataset.drag).toBe("no");
  release();
  expect(handle(view).dataset.drag).toBeUndefined();
  expect(say).not.toHaveBeenCalled();
  drag(mounted, "하나", "끝없는", "lower");
  await shown(view);
  expect(line(view).hidden).toBe(true);
  release();
  expect(say).toHaveBeenCalledWith(refusalText.openFence, true);
  expect(text()).toBe(before);
});

const key = (name: string) => new KeyboardEvent("keydown", { key: name, bubbles: true, cancelable: true });
const OUT: [string, (mounted: Mounted) => unknown][] = [
  ["Esc", () => document.dispatchEvent(key("Escape"))],
  ["the menu key", () => document.dispatchEvent(key("ContextMenu"))],
  ["a cancelled pointer", () => document.dispatchEvent(pointer("pointercancel", 0))],
  ["a window that loses the focus", () => window.dispatchEvent(new Event("blur"))],
  ["a release that was not heard", () => document.dispatchEvent(pointer("pointermove", 0))],
  ["a release with the right button down", () => document.dispatchEvent(pointer("pointermove", 0, { buttons: 2 }))],
  ["a changed text", ({ view }) => view.dispatch({ changes: { from: view.state.doc.length, insert: "밖\n" } })],
  [
    "the loss of the right to edit",
    ({ view }) => view.dispatch({ effects: locked.reconfigure(EditorState.readOnly.of(true)) }),
  ],
  ["another state", ({ view }) => view.setState(view.state)],
  ["the end of the editor", ({ view }) => view.destroy()],
];
test.each(OUT)("%s ends a drag, and the block stays where it is", async (_, end) => {
  const listeners: [string, unknown][] = [];
  const mounted = mount("하나⏎⏎둘⏎⏎셋⏎");
  for (const target of [document, window]) {
    const { addEventListener: add, removeEventListener: remove } = target;
    vi.spyOn(target, "addEventListener").mockImplementation((...args: unknown[]) => {
      listeners.push([args[0] as string, args[1]]);
      add.apply(target, args as never);
    });
    vi.spyOn(target, "removeEventListener").mockImplementation((...args: unknown[]) => {
      const at = listeners.findIndex(([type, run]) => type === args[0] && run === args[1]);
      if (at >= 0) listeners.splice(at, 1);
      remove.apply(target, args as never);
    });
  }
  const heard = () => listeners.map(([type]) => type).filter((type) => /^(pointer|keydown|blur)/.test(type));
  drag(mounted, "셋", "하나");
  await shown(mounted.view);
  expect(line(mounted.view).hidden).toBe(false);
  expect(heard()).toEqual(["pointermove", "pointerup", "pointercancel", "keydown", "blur"]);
  end(mounted);
  const after = mounted.text();
  expect(after.startsWith("하나⏎⏎둘⏎⏎셋⏎")).toBe(true);
  expect(heard()).toEqual([]);
  if (mounted.view.scrollDOM.isConnected) {
    await shown(mounted.view);
    expect(line(mounted.view).hidden).toBe(true);
    expect(handle(mounted.view).dataset.drag).toBeUndefined();
  }
  release();
  expect(mounted.text()).toBe(after);
  expect(mounted.menu).not.toHaveBeenCalled();
  expect(mounted.leave).not.toHaveBeenCalled();
});

/** The browser ends the composition when the editor loses the focus. Here only when `ends`. */
function compose({ view }: Mounted, ends: boolean) {
  const send = (type: string) => view.contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
  view.focus();
  send("compositionstart");
  if (ends) view.contentDOM.addEventListener("blur", () => send("compositionend"), { once: true });
}
const beat = () => new Promise((resolve) => setTimeout(resolve, 5));

test("a drag begins when the syllable that was open is closed", async () => {
  const mounted = mount("하나⏎⏎둘⏎⏎셋⏎");
  const { view, say, text } = mounted;
  compose(mounted, true);
  drag(mounted, "셋", "하나");
  expect(moveTo).not.toHaveBeenCalled();
  await beat();
  await shown(view);
  expect(line(view).hidden).toBe(false);
  expect(view.hasFocus).toBe(true);
  release();
  expect(text()).toBe("셋⏎⏎하나⏎⏎둘⏎");
  expect(say).not.toHaveBeenCalled();
});

test("a release while a syllable is still open says why nothing moved", async () => {
  const mounted = mount("하나⏎⏎둘⏎⏎셋⏎");
  const { view, say, menu, text } = mounted;
  compose(mounted, false);
  drag(mounted, "셋", "하나");
  await beat();
  await shown(view);
  expect(line(view).hidden).toBe(true);
  release();
  expect(say.mock.calls).toEqual([[refusalText.composing, false]]);
  // Another one begun during the drag.
  view.contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
  await beat();
  drag(mounted, "셋", "하나");
  compose(mounted, false);
  release();
  expect(say).toHaveBeenCalledTimes(2);
  expect(text()).toBe("하나⏎⏎둘⏎⏎셋⏎");
  expect(menu).not.toHaveBeenCalled();
});

test("the Esc that ends a press or a drag is not one for the editor", () => {
  const mounted = mount("하나⏎⏎둘⏎");
  const { view, tab } = mounted;
  view.dispatch({ selection: { anchor: 0, head: 2 } });
  const down = (key: string, keyCode: number) =>
    view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key, keyCode, bubbles: true, cancelable: true }));
  for (const hold of [() => press(mounted, "둘"), () => drag(mounted, "둘", "하나")]) {
    hold();
    expect(down("Escape", 27), "kept").toBe(false);
    expect(view.state.selection.main).toMatchObject({ from: 0, to: 2 });
    release();
  }
  down("Tab", 9);
  expect(tab).toHaveBeenCalledTimes(1);
  // After that it is the editor's again.
  down("Escape", 27);
  expect(view.state.selection.main.empty).toBe(true);
});

test("a press that ends before its release opens no menu", () => {
  const mounted = mount("하나⏎⏎둘⏎");
  press(mounted, "둘");
  document.dispatchEvent(key("Escape"));
  release();
  expect(mounted.menu).not.toHaveBeenCalled();
});

test("the handle of a note that is no longer shown moves nothing", () => {
  const mounted = mount("하나⏎⏎둘⏎");
  drag(mounted, "둘", "하나");
  mounted.other();
  release();
  expect(mounted.text()).toBe("하나⏎⏎둘⏎");
  expect(mounted.say).toHaveBeenCalledWith(refusalText.changed, false);
});

test("nothing is left of the handle when the edit view goes", () => {
  const { view } = mount("하나⏎");
  expect(handle(view)).not.toBeNull();
  const { scrollDOM } = view;
  view.setState(EditorState.create({ doc: "하나" }));
  expect(scrollDOM.querySelector(".cm-note-handle")).toBeNull();
});

test("undo restoring a matching slash word does not reopen the list", () => {
  const { view, text } = mount("");
  view.dispatch(view.state.replaceSelection("/h"), { userEvent: "input.type" });
  expect(view.dom.querySelector("[role=listbox]")).toBeTruthy();
  view.dispatch(view.state.replaceSelection("z"), {
    userEvent: "input.type",
    annotations: isolateHistory.of("before"),
  });
  expect(view.dom.querySelector("[role=listbox]")).toBeNull();
  undo(view);
  expect(text()).toBe("/h");
  expect(view.dom.querySelector("[role=listbox]")).toBeNull();
});

test("Backspace recovers a slash query left unmatched by undo, until Escape", () => {
  const { view, text } = mount("");
  const list = () => view.dom.querySelector("[role=listbox]");
  view.dispatch(view.state.replaceSelection("/hz"), { userEvent: "input.type" });
  view.dispatch(view.state.replaceSelection("z"), {
    userEvent: "input.type",
    annotations: isolateHistory.of("before"),
  });
  expect(text()).toBe("/hzz");
  expect(list()).toBeNull();
  undo(view);
  expect(text()).toBe("/hz");
  expect(list()).toBeNull();
  deleteCharBackward(view);
  expect(text()).toBe("/h");
  expect(list()).toBeTruthy();
  view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  expect(list()).toBeNull();
  view.dispatch(view.state.replaceSelection("z"), { userEvent: "input.type" });
  deleteCharBackward(view);
  expect(text()).toBe("/h");
  expect(list()).toBeNull();
});

test("closing either block menu removes the listeners from its detached nodes", () => {
  const mounted = mount("글");
  const { view } = mounted;
  add(mounted, "글");
  const input = view.dom.querySelector("input")!;
  const off = vi.spyOn(input, "removeEventListener");
  input.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  expect.soft(off.mock.calls.map(([type]) => type).sort()).toEqual(["blur", "input", "keydown"]);
  view.dispatch({ changes: { from: 0, to: 1, insert: "/" }, selection: { anchor: 1 }, userEvent: "input.type" });
  const list = view.dom.querySelector("[role=listbox]")!;
  const stop = vi.spyOn(list, "removeEventListener");
  view.dispatch({ selection: { anchor: 0 } });
  expect(stop.mock.calls.map(([type]) => type).sort()).toEqual(["click", "mousedown"]);
});
