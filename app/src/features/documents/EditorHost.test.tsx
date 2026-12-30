import { isolateHistory, redo } from "@codemirror/commands";
import { markdown } from "@codemirror/lang-markdown";
import { language } from "@codemirror/language";
import { EditorState, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { DocPolicy } from "../../rpc/gen/rpc";
import { editLayer } from "../notes/editor";
import { noteLanguage } from "../notes/markdown/language";
import { composing } from "./composition";
import { EditorHost } from "./EditorHost";
import { fromStore } from "./editorExtensions";
import { cacheEditor, editorSaves, editorStates, editsFor } from "./editorStates";
import { editorText } from "./editorText";
import { keyId, memoryJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

const a = { root: "vault", path: "a.md" };
const b = { root: "vault", path: "b.md" };
const note: DocPolicy = { kind: "note" };
const docs = () => useDocuments.getState();
let daemon: FakeDocumentsDaemon;
let stop: () => void;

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
beforeEach(async () => {
  daemon = new FakeDocumentsDaemon();
  daemon.write(a, "alpha");
  daemon.write(b, "beta");
  stop = docs().connect(daemon, { journal: memoryJournal(), windowId: "main" });
  docs().open(a, note);
  docs().open(b, note);
  await docs().settled();
});
afterEach(() => {
  cleanup();
  stop();
});

function editor() {
  const content = screen.getByRole("textbox", { name: "문서 편집기" });
  const view = EditorView.findFromDOM(content);
  if (!view) throw new Error("CodeMirror editor missing");
  return { content, view };
}
function type(view: EditorView, text: string) {
  act(() =>
    view.dispatch({
      changes: { from: view.state.doc.length, insert: text },
      selection: { anchor: view.state.doc.length + text.length },
      userEvent: "input.type",
      annotations: isolateHistory.of("full"),
    }),
  );
}
const undo = (content: HTMLElement) =>
  act(() => {
    fireEvent.keyDown(content, { key: "z", code: "KeyZ", keyCode: 90, ctrlKey: true });
  });

test("a returning editor does not dispatch the extensions, lock and language already installed", async () => {
  const support = await noteLanguage();
  const extension = EditorView.contentAttributes.of({ "data-current": "yes" });
  const note = (readOnly = false) => (
    <EditorHost
      docKey={a}
      languageSupport={noteLanguage}
      extensions={extension}
      layer={editLayer}
      readOnly={readOnly}
    />
  );
  const first = render(note());
  await vi.waitFor(() => expect(editor().view.state.facet(language)).toBe(support.language));
  first.unmount();
  const updates = vi.spyOn(EditorView.prototype, "update");
  const shown = render(note());
  await act(async () => {});
  expect(editor().content).toHaveAttribute("data-current", "yes");
  const repeated = updates.mock.calls.flatMap(([changes]) => changes).filter((tr) => tr.reconfigured);
  expect(repeated.length).toBe(0);
  shown.rerender(note(true));
  expect(editor().view.state.readOnly).toBe(true);
  shown.rerender(note());
  expect(editor().view.state.readOnly).toBe(false);
});

test("a large edit, its undo and redo send the exact text without serializing the whole editor", async () => {
  const middle = "중간 한글 문단\n".repeat(9000);
  const original = "첫\r\n둘\r😀\n" + middle + "시작";
  const rev = daemon.write(a, original);
  daemon.emit("documents.changed", { key: a, rev });
  await docs().settled();
  render(<EditorHost docKey={a} />);
  const { view, content } = editor();
  const end = view.state.doc.length;
  expect(end).toBeGreaterThan(64 * 1024);
  const serialized = vi.spyOn(Text.prototype, "toString");
  const first = view.state.update({
    changes: [
      { from: 0, to: 1, insert: "앞\r줄" },
      { from: 4, to: 6, insert: "👩‍💻" },
      { from: end - 2, to: end, insert: "끝" },
    ],
    annotations: isolateHistory.of("full"),
  });
  const last = first.state.update({ changes: { from: first.newDoc.length, insert: "\r\n!" } });
  act(() => view.dispatch([first, last]));
  const expected = "앞\n줄\n둘\n👩‍💻\n" + middle + "끝\n!";
  expect(docs().find(a)?.text === expected).toBe(true);
  type(view, " 한글");
  expect(docs().find(a)?.text === expected + " 한글").toBe(true);
  undo(content);
  expect(docs().find(a)?.text === expected).toBe(true);
  act(() => {
    redo(view);
  });
  expect(docs().find(a)?.text === expected + " 한글").toBe(true);
  expect(editorText(view.state) === expected + " 한글").toBe(true);
  const sizes = serialized.mock.contexts.map((doc) => (doc as Text).length);
  expect(sizes.filter((n) => n >= 64 * 1024)).toEqual([]);
});

test("a store change alone stays silent and a mixed batch publishes the complete editor text", () => {
  render(<EditorHost docKey={a} />);
  const { view } = editor();
  act(() => view.dispatch({ changes: { from: 0, to: 5, insert: "other" }, annotations: fromStore.of(true) }));
  expect(docs().find(a)?.text).toBe("alpha");
  expect(editorText(view.state)).toBe("other");
  const incoming = view.state.update({
    changes: { from: 0, to: 5, insert: "한글" },
    annotations: fromStore.of(true),
  });
  const mine = incoming.state.update({ changes: { from: 2, insert: " 😀" } });
  act(() => view.dispatch([incoming, mine]));
  expect(docs().find(a)?.text).toBe("한글 😀");
  type(view, "!");
  expect(docs().find(a)?.text).toBe("한글 😀!");
  expect(editorText(view.state)).toBe("한글 😀!");
});

test("each document keeps its own undo history across switches (AU-K1)", () => {
  const rendered = render(<EditorHost docKey={a} />);
  const first = editor();
  expect(first.view.state.doc.toString()).toBe("alpha");
  type(first.view, " one");
  type(first.view, " two");
  rendered.rerender(<EditorHost docKey={b} />);
  const second = editor();
  expect(second.view).toBe(first.view);
  expect(second.view.state.doc.toString()).toBe("beta");
  type(second.view, " three");
  rendered.rerender(<EditorHost docKey={a} />);
  const back = editor();
  expect(back.view.state.doc.toString()).toBe("alpha one two");
  undo(back.content);
  expect(back.view.state.doc.toString()).toBe("alpha one");
  expect(docs().find(a)?.text).toBe("alpha one");
  expect(docs().find(b)?.text).toBe("beta three");
  rendered.rerender(<EditorHost docKey={b} />);
  expect(editor().view.state.doc.toString()).toBe("beta three");
});

const side = "가\n".repeat(4100);
const left = "[[Old]]\n" + side;
const right = "\n" + side + "[[Old]]";
const base = left + "가" + right;
const external = "가\n" + base.replaceAll("Old", "New");
const mine = left + "각" + right;
const pass = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
    await docs().settled();
  });
const host = (key: typeof a) => <EditorHost docKey={key} languageSupport={noteLanguage} layer={editLayer} />;
function syllable(view: EditorView, first: boolean) {
  act(() => {
    if (first) view.contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    view.dispatch({
      changes: { from: left.length, to: left.length + (first ? 0 : 1), insert: first ? "가" : "각" },
      selection: { anchor: left.length + 1 },
      userEvent: first ? "input.type.compose.start" : "input.type.compose",
    });
  });
}

async function pendingDisk() {
  const rev = daemon.write(a, left + right);
  daemon.emit("documents.changed", { key: a, rev });
  await docs().settled();
  const mounted = render(host(a));
  await pass(0);
  const { view } = editor();
  syllable(view, true);
  await pass(1100);
  expect(composing(view)).toBe(true);
  expect(docs().find(a)?.state).toBe("Clean");
  expect(daemon.files.get(keyId(a))?.text === base).toBe(true);
  const old = docs().find(a)!.diskRev;
  daemon.calls.length = 0;
  const incoming = daemon.write(a, external);
  act(() => daemon.emit("documents.changed", { key: a, rev: incoming }));
  await pass(0);
  expect(view.state.doc.toString() === base).toBe(true);
  return { mounted, view, old, incoming, waiting: docs().find(a)! };
}

test.each(["Ctrl+S", "autosave", "switch", "close", "journal"] as const)(
  "an ambiguous disk reload cannot be overwritten during composition: %s",
  async (mode) => {
    vi.useFakeTimers();
    try {
      const { mounted, view, old, incoming, waiting } = await pendingDisk();
      syllable(view, false);
      if (mode === "switch") {
        mounted.rerender(host(b));
        await pass(0);
        mounted.rerender(host(a));
      } else if (mode === "close") {
        await act(async () => {
          expect(await docs().prepareWindowClose()).toBe(false);
        });
      } else if (mode === "Ctrl+S") {
        fireEvent.keyDown(view.contentDOM, { key: "s", code: "KeyS", keyCode: 83, ctrlKey: true });
      } else if (mode === "autosave") {
        await pass(1100);
      }
      await pass(350);
      expect(daemon.count("documents.save")).toBe(0);
      const journal = daemon.journals.get(keyId(a));
      expect(journal?.baseRev).toEqual(old);
      expect(journal?.text === mine).toBe(true);
      if (composing(view))
        act(() => {
          view.contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
        });
      await pass(1100);
      act(() => docs().save(a));
      await pass(0);
      expect(daemon.count("documents.save")).toBe(0);
      expect(daemon.files.get(keyId(a))?.text === external).toBe(true);
      expect(waiting.diskRev).toEqual(old);
      expect(waiting.text === base).toBe(true);
      const doc = docs().find(a)!;
      expect(doc.state).toBe("Conflict");
      expect(doc.diskRev).toEqual(old);
      expect(doc.conflictRev).toEqual(incoming);
      expect(doc.disk?.text === external && doc.text === mine).toBe(true);
      expect(view.state.doc.toString() === mine).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  },
);

const reloadAfter = ["end", "lost keyup", "switch"] as const;
test.each(reloadAfter)("a clean pending disk revision reaches the editor after %s", async (mode) => {
  vi.useFakeTimers();
  try {
    const { mounted, view, old, incoming, waiting } = await pendingDisk();
    const saveKey = { key: "s", code: "KeyS", keyCode: 83, ctrlKey: true };
    fireEvent.keyDown(view.contentDOM, saveKey);
    await pass(0);
    expect(docs().find(a)?.diskRev).toEqual(old);
    if (mode === "switch") {
      mounted.rerender(host(b));
      await pass(0);
      expect(view.state.doc.toString()).toBe("beta");
      expect(editorStates.get(waiting.id)?.doc.toString() === external).toBe(true);
      mounted.rerender(host(a));
      await pass(0);
    } else {
      act(() => {
        view.contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
      });
      // A held save key keeps the old base until release or the 50 ms fallback.
      await pass(mode === "end" ? 0 : 49);
      expect(view.state.doc.toString() === base).toBe(true);
      expect(docs().find(a)?.diskRev).toEqual(old);
      if (mode === "end") fireEvent.keyUp(view.contentDOM, saveKey);
      await pass(mode === "end" ? 0 : 1);
    }
    expect(view.state.doc.toString() === external).toBe(true);
    expect(docs().find(a)?.diskRev).toEqual(incoming);
    expect(waiting.diskRev).toEqual(old);
    expect(daemon.count("documents.save")).toBe(0);
    type(view, "!");
    await pass(1100);
    const [save] = daemon.of("documents.save");
    expect(save?.baseRev).toEqual(incoming);
    expect(save?.text === external + "!").toBe(true);
    expect(daemon.files.get(keyId(a))?.text === external + "!").toBe(true);
  } finally {
    vi.useRealTimers();
  }
});

test("a disk change reverted during composition cancels the earlier reload", async () => {
  vi.useFakeTimers();
  try {
    const { view, old } = await pendingDisk();
    const rev = daemon.write(a, base);
    act(() => daemon.emit("documents.changed", { key: a, rev }));
    await pass(0);
    act(() => {
      view.contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
    });
    await pass(0);
    expect(view.state.doc.toString() === base).toBe(true);
    expect(docs().find(a)?.diskRev?.hash).toBe(old?.hash);
  } finally {
    vi.useRealTimers();
  }
});

test("typing with 20 tabs does not stringify the 19 inactive buffers", async () => {
  const keys = [b, ...Array.from({ length: 18 }, (_, i) => ({ root: "vault", path: `tab-${i}.md` }))];
  for (const key of keys.slice(1)) {
    daemon.write(key, "other\n".repeat(200));
    docs().open(key, note);
  }
  await docs().settled();
  render(<EditorHost docKey={a} />);
  const { view } = editor();
  const reads = keys.map((key) => {
    const doc = docs().find(key)!;
    const state = EditorState.create({ doc: doc.text });
    cacheEditor(doc.id, state);
    return vi.spyOn(state.doc, "toString");
  });
  const id = docs().find(b)!.id;
  editorSaves.set(id, vi.fn());
  try {
    type(view, "x");
    expect(docs().find(a)?.text).toBe("alphax");
    expect(reads.reduce((n, read) => n + read.mock.calls.length, 0)).toBe(0);
    await act(async () => {
      docs().close(b);
      await docs().settled();
    });
    expect(editorStates.has(id)).toBe(false);
    expect(editorSaves.has(id)).toBe(false);
  } finally {
    for (const read of reads) read.mockRestore();
  }
});

test("a state without the document extensions cannot use another editor's operations", () => {
  render(<EditorHost docKey={a} />);
  expect(() => editsFor(EditorState.create())).toThrow("Missing document editor extensions");
});

test("an inactive external reload updates the cached state and remains undoable after switching back", async () => {
  const rendered = render(<EditorHost docKey={a} />);
  const previous = editor().view.state;
  const serialized = vi.spyOn(previous.doc, "toString");
  expect(editorText(previous)).toBe("alpha");
  expect(serialized).not.toHaveBeenCalled();
  rendered.rerender(<EditorHost docKey={b} />);
  const rev = daemon.write(a, "outside");
  await act(async () => {
    daemon.emit("documents.changed", { key: a, rev });
    await docs().settled();
  });
  expect(editor().view.state.doc.toString()).toBe("beta");
  serialized.mockClear();
  expect(editorText(previous)).toBe("alpha");
  expect(serialized).toHaveBeenCalledOnce();
  serialized.mockRestore();
  rendered.rerender(<EditorHost docKey={a} />);
  const { content, view } = editor();
  expect(editsFor(view.state)).toBe(editsFor(previous));
  expect(view.state.doc.toString()).toBe("outside");
  expect(editorText(view.state)).toBe("outside");
  expect(docs().find(a)).toMatchObject({ state: "Clean", editSeq: 0 });
  undo(content);
  expect(view.state.doc.toString()).toBe("alpha");
  expect(docs().find(a)).toMatchObject({ state: "Dirty", text: "alpha" });
});

test("a late disk reply cannot insert a new undo step after saving Delete", async () => {
  render(<EditorHost docKey={a} />);
  const { content, view } = editor();
  const replace = (insert: string) =>
    act(() =>
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert },
        annotations: isolateHistory.of("full"),
      }),
    );
  replace("x");
  await act(async () => {
    docs().save(a);
    await docs().settled();
  });
  let deliver!: () => void;
  const held = new Promise<void>((resolve) => {
    deliver = resolve;
  });
  const send = daemon.call.bind(daemon);
  vi.spyOn(daemon, "call").mockImplementationOnce(async (method, params) => {
    const answer = await send(method, params);
    await held;
    return answer;
  });
  docs().dispatch(docs().find(a)!.id, { type: "resync" });
  expect(daemon.count("documents.read")).toBe(1);
  undo(content);
  expect(editorText(view.state)).toBe("alpha");
  replace("");
  await act(async () => docs().save(a));
  expect(docs().find(a)).toMatchObject({ state: "Clean", text: "" });
  await act(async () => {
    deliver();
    await docs().settled();
  });
  const beforeUndo = editorText(view.state);
  undo(content);
  expect([beforeUndo, editorText(view.state)]).toEqual(["", "alpha"]);
});

test("the per-document state survives the StrictMode effect remount", () => {
  const rendered = render(
    <StrictMode>
      <EditorHost docKey={a} />
    </StrictMode>,
  );
  const first = editor();
  expect(first.view.state.doc.toString()).toBe("alpha");
  type(first.view, " one");
  expect(docs().find(a)?.text).toBe("alpha one");
  rendered.rerender(
    <StrictMode>
      <EditorHost docKey={b} />
    </StrictMode>,
  );
  rendered.rerender(
    <StrictMode>
      <EditorHost docKey={a} />
    </StrictMode>,
  );
  const back = editor();
  expect(back.view.state.doc.toString()).toBe("alpha one");
  undo(back.content);
  expect(back.view.state.doc.toString()).toBe("alpha");
  expect(docs().find(a)?.text).toBe("alpha");
});

test("Ctrl+S calls onSave once and stays inside the editor", () => {
  const onSave = vi.fn();
  render(<EditorHost docKey={a} onSave={onSave} />);
  const { content } = editor();
  const event = new KeyboardEvent("keydown", {
    key: "s",
    code: "KeyS",
    keyCode: 83,
    ctrlKey: true,
    bubbles: true,
    cancelable: true,
  });
  act(() => {
    content.dispatchEvent(event);
  });
  expect(onSave).toHaveBeenCalledTimes(1);
  expect(event.defaultPrevented).toBe(true);
  expect(content.closest("[data-keyscope]")?.getAttribute("data-keyscope")).toBe("editor");
});

test("an external reload is one undoable transaction that does not count as an edit", async () => {
  render(<EditorHost docKey={a} />);
  const { content, view } = editor();
  const rev = daemon.write(a, "outside");
  await act(async () => {
    daemon.emit("documents.changed", { key: a, rev });
    await docs().settled();
  });
  expect(view.state.doc.toString()).toBe("outside");
  expect(docs().find(a)).toMatchObject({ state: "Clean", text: "outside", editSeq: 0 });
  undo(content);
  expect(view.state.doc.toString()).toBe("alpha");
  expect(docs().find(a)).toMatchObject({ state: "Dirty", text: "alpha" });
});

test("a read-only document cannot be edited from the keyboard", async () => {
  await daemon.call("documents.take", { key: a, windowId: "other" });
  await act(async () => {
    daemon.emit("documents.lease_lost", { key: a, leaseId: "L1" });
    await docs().settled();
  });
  expect(docs().find(a)?.state).toBe("ReadOnly");
  render(<EditorHost docKey={a} />);
  const { content } = editor();
  expect(content).toHaveAttribute("contenteditable", "false");
  expect(content).toHaveAttribute("aria-readonly", "true");
});

test("section unmount and group move keep the document's undo history", () => {
  const first = render(<EditorHost docKey={a} />);
  type(editor().view, " kept");
  first.unmount();
  const other = render(<EditorHost docKey={b} />);
  type(editor().view, " other");
  other.unmount();
  render(<EditorHost docKey={a} />);
  expect(editor().view.state.doc.toString()).toBe("alpha kept");
  undo(editor().content);
  expect(docs().find(a)?.text).toBe("alpha");
  expect(docs().find(b)?.text).toBe("beta other");
});

test("renaming and recreating the old path keeps independent document undo histories", async () => {
  const renamed = { ...a, path: "renamed.md" };
  const rendered = render(<EditorHost docKey={a} />);
  type(editor().view, " retained");
  await act(async () => {
    daemon.move(a, renamed);
    await docs().settled();
  });
  rendered.rerender(<EditorHost docKey={renamed} />);
  expect(editor().view.state.doc.toString()).toBe("alpha retained");
  await act(async () => {
    daemon.write(a, "recreated");
    docs().open(a, note);
    await docs().settled();
  });
  rendered.rerender(<EditorHost docKey={a} />);
  type(editor().view, " independent");
  rendered.rerender(<EditorHost docKey={renamed} />);
  undo(editor().content);
  expect(docs().find(renamed)?.text).toBe("alpha");
  expect(docs().find(a)?.text).toBe("recreated independent");
});

test("a document first shown has its cursor where `start` says, and keeps its own place afterwards", async () => {
  daemon.write(a, "하나\r\n둘\n");
  await docs().settled();
  const start = vi.fn((doc: Text) => doc.length);
  const rendered = render(<EditorHost docKey={b} start={start} />);
  expect(editor().view.state.selection.main.head).toBe(4);
  rendered.rerender(<EditorHost docKey={a} start={start} />);
  const { view } = editor();
  expect(start.mock.calls.map(([doc]) => doc.toString())).toEqual(["beta", view.state.doc.toString()]);
  act(() => view.dispatch({ selection: { anchor: 1 } }));
  rendered.rerender(<EditorHost docKey={b} start={start} />);
  rendered.rerender(<EditorHost docKey={a} start={start} />);
  expect(editor().view.state.selection.main.head).toBe(1);
  expect(start).toHaveBeenCalledTimes(2);
});

test("a given language is put on in place of the one the name asks for", async () => {
  const support = markdown();
  render(<EditorHost docKey={a} language="a.ts" languageSupport={() => Promise.resolve(support)} />);
  await vi.waitFor(() => expect(editor().view.state.facet(language)).toBe(support.language));
});
