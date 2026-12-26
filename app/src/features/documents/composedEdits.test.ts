import { redo, undo } from "@codemirror/commands";
import { EditorState } from "@codemirror/state";
import { EditorView, runScopeHandlers } from "@codemirror/view";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { editLayer } from "../notes/editor";
import { noteLanguage } from "../notes/markdown/language";
import { documentExtensions } from "./editorExtensions";
import { withLayer } from "./editorLayer";
import { bringIn, fullText } from "./outsideText";

const language = await noteLanguage();
let view: EditorView;
let stored = "";
const text = () => view.state.doc.toString();
const compose = (type: string) => view.contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
function open(doc: string, anchor: number) {
  stored = doc;
  const state = EditorState.create({
    doc,
    selection: { anchor },
    extensions: [
      documentExtensions(
        {
          edit(next) {
            stored = next;
          },
          save() {},
        },
        false,
        "글",
      ),
      language,
    ],
  });
  view = new EditorView({ parent: document.body, state: withLayer(state, editLayer) });
}
function type(at: number, syllable: string, initial = false) {
  view.dispatch({
    changes: { from: at, to: at + (initial ? 0 : 1), insert: syllable },
    selection: { anchor: at + 1 },
    userEvent: initial ? "input.type.compose.start" : "input.type.compose",
  });
}
beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  view?.destroy();
  vi.useRealTimers();
});

test.each(["둘째\n", "", "둘째\n한 줄\n한 줄\n"])(
  "a repeated syllable stays between links after %s",
  async (context) => {
    const left = "[[Old]]\n" + "abc\n".repeat(4100) + "가\n\n" + context;
    const before = left + "\n[[Old]]";
    open(before, left.length);
    compose("compositionstart");
    type(left.length, "가", true);
    bringIn(view, text().replaceAll("Old", "New"));
    type(left.length, "각");
    const wanted = left.replace("Old", "New") + "각\n[[New]]";
    expect(stored === wanted).toBe(true);
    expect(fullText(view.state) === wanted).toBe(true);
    compose("compositionend");
    await vi.advanceTimersByTimeAsync(0);
    expect(text() === wanted).toBe(true);
    expect(undo(view)).toBe(true);
    expect(text() === left + "각\n[[Old]]").toBe(true);
    expect(undo(view)).toBe(true);
    expect(text() === before).toBe(true);
  },
);

test("indistinguishable lines wait for the end of the syllable", async () => {
  const side = "가\n".repeat(4100);
  const left = "[[Old]]\n" + side;
  const right = "\n" + side + "[[Old]]";
  open(left + right, left.length);
  compose("compositionstart");
  type(left.length, "가", true);
  bringIn(view, text().replaceAll("Old", "New"));
  type(left.length, "각");
  expect(text() === left + "각" + right).toBe(true);
  expect(stored.includes("New각")).toBe(false);
  compose("compositionend");
  await vi.advanceTimersByTimeAsync(0);
  expect(text() === (left + "각" + right).replaceAll("Old", "New")).toBe(true);
  expect(fullText(view.state) === text()).toBe(true);
});

// Extend the randomized 14.8 histories with real Markdown commands, composition and complete undo.
test("seeded empty items, repeated lines and outside rewrites undo to the initial note", async () => {
  let seed = 1408;
  const pick = <T>(values: T[]) => values[(seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) % values.length]!;
  for (let i = 0; i < 12; i++) {
    const item = pick(["- [ ] ", "1. [x] ", "> - [ ] ", "  - [ ] "]);
    const syllable = pick(["가", "나", "다"]);
    const word = pick(["각", "난", "달"]);
    const start = "[[Old]]\n\n- parent\n" + item;
    const before = start + " \n\n" + "abc\n".repeat(4100) + syllable + "\n둘째\n\n[[Old]]";
    open(before, start.length);
    expect(runScopeHandlers(view, new KeyboardEvent("keydown", { key: "Enter" }), "editor")).toBe(true);
    expect(text()).toContain("- parent\n");
    const at = text().lastIndexOf("\n[[Old]]");
    view.dispatch({ selection: { anchor: at } });
    compose("compositionstart");
    type(at, syllable, true);
    const pending = text();
    bringIn(view, pending.replaceAll("Old", "New"));
    type(at, word);
    compose("compositionend");
    await vi.advanceTimersByTimeAsync(0);
    const after = (pending.slice(0, at) + word + pending.slice(at + 1)).replaceAll("Old", "New");
    expect(text() === after && stored === after).toBe(true);
    for (let count = 0; undo(view); count++) {
      expect(count).toBeLessThan(10);
      await Promise.resolve();
    }
    expect(text() === before && stored === before).toBe(true);
    while (redo(view)) await Promise.resolve();
    expect(text() === after).toBe(true);
    view.destroy();
  }
});
