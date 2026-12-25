import { isolateHistory, redo, redoDepth, undo, undoDepth } from "@codemirror/commands";
import { Compartment, EditorState, type Extension, StateEffect, StateField, Transaction } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin, WidgetType } from "@codemirror/view";
import { act, cleanup, render, screen } from "@testing-library/react";
import { createElement } from "react";
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import type { DocPolicy } from "../../rpc/gen/rpc";
import { codeColors, codeLook, codeTheme } from "../../ui/code/theme";
import { editLayer } from "../notes/editor";
import { guard } from "../notes/editor/guard";
import { noteLanguage } from "../notes/markdown/language";
import { EditorHost } from "./EditorHost";
import { documentExtensions, editing, editingSlot, fromStore } from "./editorExtensions";
import { layerSlot, setStateSafely, updateSafely, withLayer } from "./editorLayer";
import { memoryJournal } from "./offlineJournal";
import { bringIn } from "./outsideText";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const key = { root: "vault", path: "a.md" };
const note: DocPolicy = { kind: "note" };
const docs = () => useDocuments.getState();

// jsdom has no layout. Supply only Range geometry; the editor stays real.
const rangeGeometry = ["getClientRects", "getBoundingClientRect"] as const;
const originalGeometry = rangeGeometry.map((name) => Object.getOwnPropertyDescriptor(Range.prototype, name));
beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
afterAll(() => {
  rangeGeometry.forEach((name, index) => {
    const original = originalGeometry[index];
    if (original) Object.defineProperty(Range.prototype, name, original);
    else Reflect.deleteProperty(Range.prototype, name);
  });
});

// Extensions that break CodeMirror's rules on purpose: nothing of the inner net is around them.
const boom = (state: EditorState) => state.doc.toString().includes("!");
/** Throws while the state is computed, so the view has not changed yet. */
const inState = StateField.define<number>({
  create: () => 0,
  update(value, tr) {
    if (tr.docChanged && boom(tr.state)) throw new Error("field");
    return value;
  },
});
/** Throws while the screen is drawn, with the state already taken. */
const inDrawing = EditorView.decorations.of((view) => {
  if (boom(view.state)) throw new Error("decorations");
  return Decoration.none;
});

beforeEach(() => {
  vi.spyOn(console, "error").mockImplementation(() => {});
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function mount(doc: string, layer: Extension) {
  const slot = new Compartment();
  const seen: Transaction[] = [];
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc,
      extensions: [
        layerSlot.of(layer),
        slot.of(editing(false, "글")),
        documentExtensions({ edit() {}, save() {} }, false, "글").slice(5),
        EditorView.updateListener.of((update) => seen.push(...update.transactions)),
      ],
    }),
  });
  return { view, seen, slot };
}
const insert = (state: EditorState, text: string) =>
  state.update({
    changes: { from: state.doc.length, insert: text },
    selection: { anchor: state.doc.length + text.length },
    userEvent: "input.type",
    annotations: isolateHistory.of("full"),
  });

describe("updateSafely", () => {
  test.each([
    ["undo", "state"],
    ["undo", "drawing"],
    ["redo", "state"],
    ["redo", "drawing"],
  ])("keeps %s in history when the layer fails during %s", async (event, phase) => {
    const language = await noteLanguage();
    let armed = false;
    const fail = () => {
      if (armed) throw new Error(phase);
    };
    const broken =
      phase === "state"
        ? StateField.define({
            create: () => 0,
            update(value, tr) {
              if (tr.isUserEvent(event)) fail();
              return value;
            },
          })
        : EditorView.decorations.of(() => {
            fail();
            return Decoration.none;
          });
    const failed = vi.fn();
    const state = EditorState.create({
      doc: "text",
      selection: { anchor: 4 },
      extensions: [documentExtensions({ edit() {}, save() {} }, false, "글"), language],
    });
    const view = new EditorView({
      state: withLayer(state, [editLayer, broken]),
      dispatchTransactions: (trs, v) => {
        updateSafely(v, trs, failed);
      },
    });
    try {
      view.dispatch(insert(view.state, "!"));
      if (event === "redo") {
        view.dispatch(insert(view.state, "?"));
        undo(view);
        undo(view);
      }
      armed = true;
      expect((event === "undo" ? undo : redo)(view)).toBe(true);
      expect(failed).toHaveBeenCalledExactlyOnceWith(new Error(phase));
      const check = (typed: boolean) => {
        expect(view.state.doc.toString()).toBe(typed ? "text!" : "text");
        expect(undoDepth(view.state)).toBe(Number(typed));
        expect(redoDepth(view.state)).toBe(Number(!typed) + Number(event === "redo"));
      };
      check(event === "redo");
      if (event === "undo") redo(view);
      check(true);
      undo(view);
      check(false);
      expect(undo(view)).toBe(false);
      redo(view);
      check(true);
      if (event === "redo") {
        expect(redo(view)).toBe(true);
        expect(view.state.doc.toString()).toBe("text!?");
      }
    } finally {
      view.destroy();
    }
  });
  test("sends the same change again while nothing has been touched", () => {
    const { view, seen, slot } = mount("alpha", inState);
    const mark = StateEffect.define<number>();
    const failed = vi.fn();
    const tr = view.state.update({
      changes: { from: 5, insert: " !" },
      effects: [mark.of(1), slot.reconfigure(editing(true, "글"))],
      userEvent: "input.type.compose",
      annotations: [fromStore.of(true), isolateHistory.of("full")],
    });
    expect(updateSafely(view, [tr], failed)).toBe("again");
    expect(view.state.doc.toString()).toBe("alpha !");
    expect(view.state.readOnly).toBe(true);
    expect(layerSlot.get(view.state)).toBe(codeColors);
    expect(undoDepth(view.state)).toBe(1);
    expect(seen).toHaveLength(1);
    expect(seen[0]?.annotation(fromStore)).toBe(true);
    expect(seen[0]?.isUserEvent("input.type.compose")).toBe(true);
    expect(seen[0]?.effects.some((effect) => effect.is(mark))).toBe(true);
    expect(failed).toHaveBeenCalledTimes(1);
    view.destroy();
  });

  test.each([
    ["a half drawn screen", inDrawing, 1],
    ["several transactions", inState, 2],
  ])("builds the state again after %s", (_, layer, count) => {
    const { view, seen } = mount("alpha", layer);
    const first = insert(view.state, count === 1 ? " !" : " one");
    const all = count === 1 ? [first] : [first, insert(first.state, " !")];
    const failed = vi.fn();
    expect(updateSafely(view, all, failed)).toBe("rebuilt");
    const text = count === 1 ? "alpha !" : "alpha one !";
    expect(view.state.doc.toString()).toBe(text);
    expect(view.contentDOM.textContent).toBe(text);
    expect(view.state.selection.main.head).toBe(text.length);
    expect(undoDepth(view.state)).toBe(count);
    expect(layerSlot.get(view.state)).toBe(codeColors);
    expect(seen).toHaveLength(0);
    expect(failed).toHaveBeenCalledTimes(1);
    view.destroy();
  });

  test("catches the change that puts the layer in", () => {
    const { view } = mount("alpha !", codeColors);
    const tr = view.state.update({ effects: layerSlot.reconfigure(inDrawing) });
    expect(updateSafely(view, [tr], () => {})).toBe("rebuilt");
    expect(layerSlot.get(view.state)).toBe(codeColors);
    expect(view.contentDOM.textContent).toBe("alpha !");
    view.destroy();
  });

  test("a rebuilt editor keeps the lock and what kind of change it was", () => {
    const { view, slot } = mount("alpha", inDrawing);
    const before = view.state;
    const tr = before.update({
      changes: { from: 5, insert: " !" },
      effects: slot.reconfigure(editing(true, "글")),
      annotations: [Transaction.addToHistory.of(false), Transaction.remote.of(true)],
    });
    const rebuilt = vi.spyOn(view, "setState");
    expect(updateSafely(view, [tr], () => {})).toBe("rebuilt");
    expect(view.state.readOnly).toBe(true);
    expect(undoDepth(view.state)).toBe(0);
    expect(rebuilt).toHaveBeenCalledTimes(1);
    view.destroy();
  });

  test("a change sent again stays remote and out of the history", () => {
    const { view, seen } = mount("alpha", inState);
    const tr = view.state.update({
      changes: { from: 5, insert: " !" },
      annotations: [Transaction.addToHistory.of(false), Transaction.remote.of(true)],
    });
    expect(updateSafely(view, [tr], () => {})).toBe("again");
    expect(seen[0]?.annotation(Transaction.remote)).toBe(true);
    expect(undoDepth(view.state)).toBe(0);
    view.destroy();
  });

  test("lets an editor without a layer throw as before", () => {
    const { view } = mount("alpha", codeColors);
    const failed = vi.fn();
    const tr = view.state.update({ changes: { from: 0, insert: "x" } });
    vi.spyOn(view, "update").mockImplementation(() => {
      throw new Error("core");
    });
    expect(() => updateSafely(view, [tr], failed)).toThrow("core");
    expect(failed).not.toHaveBeenCalled();
    view.destroy();
  });
});

describe("setStateSafely", () => {
  class Broken extends WidgetType {
    toDOM(): HTMLElement {
      throw new Error("widget");
    }
  }
  const widget = EditorView.decorations.of(Decoration.set([Decoration.widget({ widget: new Broken() }).range(0)]));

  test("shows a state that cannot be drawn without its layer", () => {
    const { view } = mount("", codeColors);
    const state = withLayer(EditorState.create({ doc: "alpha", extensions: layerSlot.of(codeColors) }), widget);
    const failed = vi.fn();
    setStateSafely(view, state, failed);
    expect(view.contentDOM.textContent).toBe("alpha");
    expect(layerSlot.get(view.state)).toBe(codeColors);
    expect(failed).toHaveBeenCalledTimes(1);
    view.destroy();
  });

  test("gives the same state back when the slot already matches", () => {
    const state = EditorState.create({ extensions: layerSlot.of(codeColors) });
    expect(withLayer(state, undefined)).toBe(state);
    const layered = withLayer(state, widget);
    expect(layered).not.toBe(state);
    expect(withLayer(layered, widget)).toBe(layered);
  });
});

test("an editor without a layer keeps its extensions in the former order", () => {
  expect(codeTheme).toEqual([codeLook, codeColors]);
  const list = documentExtensions({ edit() {}, save() {} }, false, "글");
  expect(list[1]).toBe(codeLook);
  const state = EditorState.create({ extensions: list });
  expect(layerSlot.get(state)).toBe(codeColors);
  expect((list[2] as unknown as { inner: unknown }).inner).toBe(codeColors);
});

describe("EditorHost", () => {
  let daemon: FakeDocumentsDaemon;
  let stop: () => void;
  beforeEach(async () => {
    daemon = new FakeDocumentsDaemon();
    daemon.write(key, "alpha");
    stop = docs().connect(daemon, { journal: memoryJournal(), windowId: "main" });
    docs().open(key, note);
    await docs().settled();
  });
  afterEach(() => {
    cleanup();
    stop();
  });

  function shown(layer: Extension, onLayerFailed: () => void) {
    const edit = vi.spyOn(docs(), "dispatch");
    // The store copies the property to each new state, so an earlier test's spy is still there.
    edit.mockClear();
    render(createElement(EditorHost, { docKey: key, layer, onLayerFailed }));
    const view = EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" }));
    if (!view) throw new Error("CodeMirror editor missing");
    const edits = () => edit.mock.calls.filter(([, event]) => event.type === "edit").length;
    return { view, edits };
  }
  const type = (view: EditorView, text: string) => act(() => view.dispatch(insert(view.state, text)));

  test.each([
    ["the change sent again", inState],
    ["the rebuilt editor", inDrawing],
  ])("hands the store what was typed once: %s", (_, layer) => {
    const failed = vi.fn();
    const { view, edits } = shown(layer, failed);
    type(view, " !");
    expect(docs().find(key)?.text).toBe("alpha !");
    expect(edits()).toBe(1);
    expect(undoDepth(view.state)).toBe(1);
    expect(view.state.readOnly).toBe(false);
    expect(failed).toHaveBeenCalledTimes(1);
    type(view, " more");
    expect(docs().find(key)?.text).toBe("alpha ! more");
    expect(failed).toHaveBeenCalledTimes(1);
  });

  test.each([
    ["the change sent again", inState],
    ["the rebuilt editor", inDrawing],
  ])("does not take a change from outside for the user's: %s", (_, layer) => {
    const { view, edits } = shown(layer, () => {});
    act(() => bringIn(view, "alpha !"));
    expect(view.state.doc.toString()).toBe("alpha !");
    expect(edits()).toBe(0);
    expect(layerSlot.get(view.state)).toBe(codeColors);
  });

  test("keeps the slot empty when the failed document comes back", () => {
    const failed = vi.fn();
    const edit = vi.fn();
    const first = render(createElement(EditorHost, { docKey: key, layer: inDrawing, onLayerFailed: failed }));
    const view = () => EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" })) as EditorView;
    act(() => view().dispatch(insert(view().state, " !")));
    first.unmount();
    render(createElement(EditorHost, { docKey: key, layer: inDrawing, onLayerFailed: edit }));
    expect(view().state.doc.toString()).toBe("alpha !");
    expect(layerSlot.get(view().state)).toBe(codeColors);
    expect(edit).not.toHaveBeenCalled();
    expect(failed).toHaveBeenCalledTimes(1);
  });

  test("hands the typed text to the store even if the screen's callback throws", () => {
    const { view } = shown(inDrawing, () => {
      throw new Error("callback");
    });
    expect(() => type(view, " !")).toThrow("callback");
    expect(docs().find(key)?.text).toBe("alpha !");
  });

  const other = { root: "vault", path: "b.md" };
  const host = (path: typeof key, layer: Extension, onLayerFailed: () => void = () => {}) =>
    createElement(EditorHost, { docKey: path, layer, onLayerFailed });
  async function withOther() {
    daemon.write(other, "beta");
    docs().open(other, note);
    await docs().settled();
  }
  const current = () => EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" })) as EditorView;

  test("keeps newer text from disk in a document whose layer fails while it is off screen", async () => {
    await withOther();
    const rendered = render(host(key, inState));
    rendered.rerender(host(other, inState));
    await act(async () => {
      daemon.emit("documents.changed", { key, rev: daemon.write(key, "alpha! from disk") });
      await docs().settled();
    });
    rendered.rerender(host(key, inState));
    expect(current().state.doc.toString()).toBe("alpha! from disk");
    type(current(), " typed");
    expect(docs().find(key)?.text).toBe("alpha! from disk typed");
    await act(async () => {
      docs().dispatch(docs().find(key)?.id ?? "", { type: "save" });
      await docs().settled();
    });
    expect([...daemon.files.values()].map((file) => file.text)).toContain("alpha! from disk typed");
  });

  test("leaves the next document its edit view when the last one fails while it is put away", async () => {
    await withOther();
    const destroys = [
      guard,
      ViewPlugin.define(() => ({
        destroy: () => {
          throw new Error("destroy");
        },
      })),
    ];
    const failed = vi.fn();
    const rendered = render(host(key, destroys, failed));
    vi.useFakeTimers();
    try {
      rendered.rerender(host(other, destroys, failed));
      act(() => {
        vi.runAllTimers();
      });
    } finally {
      vi.useRealTimers();
    }
    expect(layerSlot.get(current().state)).toBe(destroys);
    expect(failed).not.toHaveBeenCalled();
  });

  test("goes to a new place once, in the transaction of the layer that came with it", () => {
    const layer = EditorView.editorAttributes.of({ class: "layered" });
    const place = EditorView.scrollIntoView(3);
    const shown = (props: Partial<Parameters<typeof EditorHost>[0]>) =>
      createElement(EditorHost, { docKey: key, ...props });
    const rendered = render(shown({}));
    const sent = vi.spyOn(current(), "update");
    const withPlace = () =>
      sent.mock.calls.flatMap(([transactions]) =>
        transactions.filter(({ effects }) => effects.some(({ value }) => value === place.value)),
      );
    rendered.rerender(shown({ layer, place }));
    expect(withPlace()).toHaveLength(1);
    expect(withPlace()[0]?.effects).toHaveLength(2);
    expect(layerSlot.get(current().state)).toBe(layer);
    // The same object says nothing new, with another layer or another drawing of the page.
    rendered.rerender(shown({ place }));
    rendered.rerender(shown({ place, readOnly: true }));
    expect(withPlace()).toHaveLength(1);
    expect(layerSlot.get(current().state)).toBe(codeColors);
  });

  test("sends a new layer and locks with the state it puts in", () => {
    const rendered = render(createElement(EditorHost, { docKey: key }));
    const view = EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" })) as EditorView;
    const layer = EditorView.editorAttributes.of({ class: "layered" });
    rendered.rerender(createElement(EditorHost, { docKey: key, layer }));
    expect(layerSlot.get(view.state)).toBe(layer);
    expect(view.dom.classList.contains("layered")).toBe(true);
    rendered.rerender(createElement(EditorHost, { docKey: key, layer, readOnly: true }));
    expect(view.state.readOnly).toBe(true);
    expect(editingSlot.get(view.state)).toBeDefined();
  });
});
