import { history, undo } from "@codemirror/commands";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { rowNote } from "../notes/editor/drawn/properties";
import { watchComposition } from "./composition";
import { bringIn, outsideText, settled } from "./outsideText";

let view: EditorView;
function open(marked: string) {
  view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc: marked.replace("¦", ""),
      selection: { anchor: marked.indexOf("¦") },
      extensions: [history(), watchComposition, outsideText, rowNote],
    }),
  });
}
const compose = (type: string) => view.contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true }));
const text = () => view.state.doc.toString();
const type = (insert: string, userEvent = "input.type.compose") => {
  const from = view.state.selection.main.head;
  view.dispatch({ changes: { from, insert }, selection: { anchor: from + insert.length }, userEvent });
};
beforeEach(() => void vi.useFakeTimers());
afterEach(() => {
  view.destroy();
  vi.useRealTimers();
});
const first = "---\ndevbox-row: ops/a\nstate: a\n---\n";
const second = first.replace("state: a", "state: b");
test("attaching a row and updating its value survive undo to the beginning", () => {
  open("본문¦");
  type(" 하나", "input.type");
  const steps = vi.spyOn(view, "dispatch");
  bringIn(view, first + "본문 하나");
  expect(steps).toHaveBeenCalledTimes(1);
  expect(text()).toBe(first + "본문 하나");
  type(" 둘", "input.type");
  bringIn(view, second + "본문 하나 둘!");
  expect(text()).toBe(second + "본문 하나 둘!");
  expect(undo(view)).toBe(true);
  expect(text()).toBe(second + "본문 하나 둘");
  while (undo(view)) expect(text().startsWith(second)).toBe(true);
  expect(text()).toBe(second + "본문");
});

test("held row changes go in together without putting the properties in body history", () => {
  open(first + "글¦");
  compose("compositionstart");
  type("하", "input.type.compose.start");
  bringIn(view, second + "앞 글하");
  type("나");
  const hidden = settled(view.state);
  expect(hidden.doc.toString()).toBe(second + "앞 글하나");
  let left = hidden;
  while (
    undo({
      state: left,
      dispatch: (tr) => {
        left = tr.state;
      },
    })
  )
    expect(left.doc.toString().startsWith(second)).toBe(true);
  expect(left.doc.toString()).toBe(second + "글");
  expect(text()).toBe(first + "글하나");
  const steps = vi.spyOn(view, "dispatch");
  compose("compositionend");
  vi.runAllTimers();
  expect(steps).toHaveBeenCalledTimes(1);
  expect(steps.mock.calls[0]?.[0]).toHaveLength(2);
  expect(text()).toBe(second + "앞 글하나");
  expect(view.state.selection.main.head).toBe(text().length);
  while (undo(view)) expect(text().startsWith(second)).toBe(true);
  expect(text()).toBe(second + "글");
});

test("a row attached at the first open cursor precedes the composed text", () => {
  open("¦본문");
  compose("compositionstart");
  bringIn(view, first + "본문");
  type("글");
  compose("compositionend");
  vi.runAllTimers();
  expect(text()).toBe(first + "글본문");
  expect(view.state.selection.main.head).toBe(first.length + 1);
  expect(undo(view)).toBe(true);
  expect(text()).toBe(first + "본문");
});

test("direct typing in a source property is still undoable", () => {
  open(first.replace("state: a", "state: a¦") + "글");
  type("b", "input.type");
  expect(undo(view)).toBe(true);
  expect(text()).toBe(first + "글");
});

test("a property update under an escaped row key stays outside body undo", () => {
  const escaped = (text: string) => text.replace("devbox-row", '"devbox\\u002drow"');
  open(escaped(first) + "글¦");
  type("자", "input.type");
  bringIn(view, escaped(second) + "글자");
  while (undo(view)) {}
  expect(text()).toBe(escaped(second) + "글");
});
