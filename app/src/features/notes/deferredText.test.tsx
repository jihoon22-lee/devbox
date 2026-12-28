import { isolateHistory, redo, undo } from "@codemirror/commands";
import { Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { EditorHost } from "../documents/EditorHost";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { NotesSession } from "./session";
import { NotesWire } from "./test-wire";

vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
Object.defineProperty(Range.prototype, "getBoundingClientRect", { configurable: true, value: () => new DOMRect() });

const a = noteKey("a.md");
const b = noteKey("b.md");
const source = "# 처음\n\n" + `${"한글 문단과 👩‍💻 ".repeat(48)}\n\n`.repeat(128) + "끝";
const docs = () => useDocuments.getState();
const current = () => docs().find(a)!;
const advance = (ms: number) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
    await docs().settled();
  });
const editor = () => EditorView.findFromDOM(screen.getByRole("textbox", { name: /편집기/ }))!;
const insert = (view: EditorView, value: string) => {
  const from = view.state.doc.length;
  view.dispatch({ changes: { from, insert: value }, userEvent: "input.type", annotations: isolateHistory.of("full") });
};

// A full string can come either from CodeMirror or by joining the pieces of a change.
function copies(run: () => void) {
  const join = vi.spyOn(Array.prototype, "join");
  const stringify = vi.spyOn(Text.prototype, "toString");
  try {
    run();
    return [...join.mock.results, ...stringify.mock.results].filter(
      (r) => r.type === "return" && typeof r.value === "string" && r.value.length >= source.length,
    ).length;
  } finally {
    join.mockRestore();
    stringify.mockRestore();
  }
}

beforeEach(() => {
  useNoteViews.setState({ modes: {}, failed: {}, last: "edit", wide: false });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test.each([
  { preview: false, cr: false },
  { preview: true, cr: false },
  { preview: true, cr: true },
])(
  "typing with the outline and database watches does not assemble the note (preview $preview, CR $cr)",
  async ({ preview, cr }) => {
    const wire = new NotesWire();
    wire.docs.write(a, cr ? source.replace("\n\n", "\n\r") : source);
    wire.handlers["notes.render"] = () => ({ html: "<p>미리보기 본문</p>", mermaid: [] });
    render(
      <TooltipProvider>
        <RpcProvider client={wire.client}>
          <NotesSession journal={memoryJournal()} windowId="main" />
          <NoteView path={a.path} onOpen={() => {}} />
        </RpcProvider>
      </TooltipProvider>,
    );
    await waitFor(() => expect(editor().state.readOnly).toBe(false));
    const toggle = screen.getByRole("button", { name: "미리보기 분할" });
    if (toggle.getAttribute("aria-pressed") !== String(preview)) fireEvent.click(toggle);
    if (preview) await screen.findByText("미리보기 본문");
    const view = editor();
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    const count = copies(() => {
      for (const key of ["ㄱ", "가", "갇", "같"]) {
        const end = view.state.doc.length;
        act(() => view.dispatch({ changes: { from: end - 1, to: end, insert: key }, userEvent: "input.type" }));
      }
      act(() => insert(view, " 🧩"));
    });
    expect(count).toBe(0);
    expect(current().editSeq).toBe(5);
    expect(current().state).toBe("Dirty");
    await advance(299);
    expect(wire.requests("documents.journal")).toHaveLength(0);
    const text = source.slice(0, -1) + "같 🧩";
    if (preview) expect(wire.requests("notes.render").at(-1)?.text === text).toBe(true);
    await advance(1);
    expect(wire.requests("documents.journal").at(-1)?.text === text).toBe(true);
    await advance(700);
    expect(wire.requests("documents.save").at(-1)?.text === text).toBe(true);
    expect(current().state).toBe("Clean");
  },
);

async function open() {
  const daemon = new FakeDocumentsDaemon();
  daemon.write(a, source);
  daemon.write(b, "다른 노트");
  const journal = memoryJournal();
  const stop = docs().connect(daemon, { journal, windowId: "main" });
  docs().open(a, { kind: "note" });
  docs().open(b, { kind: "note" });
  await docs().settled();
  const host = render(<EditorHost docKey={a} />);
  return { daemon, journal, stop, host };
}

test("a previously published version stays synchronous across a switch, undo, redo and early save", async () => {
  const { daemon, stop, host } = await open();
  try {
    const view = editor();
    act(() => insert(view, " 하나"));
    const before = current();
    act(() => insert(view, " 둘"));
    host.rerender(<EditorHost docKey={b} />);
    expect(copies(() => act(() => insert(view, "!")))).toBe(0);
    host.rerender(<EditorHost docKey={a} />);
    act(() => {
      undo(view);
    });
    const restored = current();
    act(() => {
      redo(view);
    });
    act(() => insert(view, " 끝"));
    fireEvent.keyDown(view.contentDOM, { key: "s", code: "KeyS", ctrlKey: true });
    await act(() => docs().settled());
    expect(daemon.of("documents.save")[0]?.text === source + " 하나 둘 끝").toBe(true);
    expect(before.text === source + " 하나").toBe(true);
    expect(restored.text === before.text).toBe(true);
    expect(current().text === source + " 하나 둘 끝").toBe(true);
    expect(docs().find(b)?.text).toBe("다른 노트!");
  } finally {
    host.unmount();
    stop();
  }
});

test("offline keep, restore and a lost lease all retain the last character without another key", async () => {
  const { daemon, journal, stop, host } = await open();
  try {
    daemon.disconnect();
    act(() => {
      insert(editor(), "가");
      insert(editor(), "각");
    });
    const text = source + "가각";
    await act(async () => {
      expect(await docs().closeSafely(a, "keep")).toBe(true);
      daemon.reconnect();
      await docs().settled();
      docs().open(a, { kind: "note" });
      await docs().settled();
    });
    expect((await journal.get(a))?.kind).toBe("draft");
    expect(current().recovery?.text === text).toBe(true);
    act(() => docs().restore(a));
    act(() => insert(editor(), "!"));
    act(() => docs().dispatch(current().id, { type: "leaseLost", reason: "taken", leaseId: current().leaseId }));
    expect(current().state).toBe("ReadOnly");
    expect(current().text === text + "!").toBe(true);
    expect(daemon.files.get(keyId(a))?.text === source).toBe(true);
  } finally {
    host.unmount();
    stop();
  }
});

test("the offline journal keeps its original deadline and closing never skips a later edit", async () => {
  vi.useFakeTimers();
  const { daemon, journal, stop, host } = await open();
  try {
    const view = editor();
    daemon.disconnect();
    act(() => insert(view, "첫"));
    await advance(299);
    expect(await journal.get(a)).toBeUndefined();
    act(() => insert(view, "째"));
    await advance(1);
    const first = await journal.get(a);
    expect(first?.kind === "draft" && first.seq === 2 && first.text === source + "첫째").toBe(true);
    act(() => insert(view, " 둘째"));
    await act(async () => {
      expect(await docs().prepareWindowClose()).toBe(false);
    });
    const last = await journal.get(a);
    expect(last?.kind === "draft" && last.seq === 3 && last.text === source + "첫째 둘째").toBe(true);
    expect(current().state).toBe("Dirty");
    expect(docs().windowClosing).toBe(false);
  } finally {
    host.unmount();
    stop();
  }
});
