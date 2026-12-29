import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Profiler } from "react";
import { afterEach, beforeEach, expect, onTestFinished, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { EditorHost } from "../documents/EditorHost";
import { activeEditors } from "../documents/editorStates";
import { closedDoc } from "../documents/machine";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import * as outline from "./outline";
import { NotesSession } from "./session";
import { holdNote, NotesWire } from "./test-wire";
import { useOutline } from "./useOutline";
// Keep Vite's first transform of the editor outside the waits for the editor and preview.
import "./NoteBody";

// What shows the state of the document reads it itself, and is drawn with it.
vi.mock("./SaveStatus", () => ({ SaveStatus: () => null }));
vi.mock("./ReadOnlyBar", () => ({ OpenError: () => null, ReadOnlyBar: () => null, SaveError: () => null }));
vi.mock("./CompareView", () => ({ CompareView: () => null }));
vi.mock("./RecoveryView", () => ({ RecoveryView: () => null }));

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

beforeEach(() => useDocuments.setState({ docs: {} }));
afterEach(() => {
  cleanup();
  activeEditors.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

function showNote(text: string) {
  holdNote("a.md", text);
  const editor = new EditorView({ doc: text, extensions: markdownLanguage });
  activeEditors.set("a.md", editor);
  onTestFinished(() => editor.destroy());
  return editor;
}

test("returning to the same document reuses the completed outline without parsing the body again", () => {
  const text = "---\ntitle: 노트\n---\n\n# 첫째\n";
  const editor = showNote(text);
  const first = renderHook(() => useOutline("a.md", true));
  expect(first.result.current).toEqual([{ level: 1, text: "첫째", at: text.indexOf("#") }]);
  first.unmount();

  // The selection belongs to a new editor state, but the immutable document is still the same.
  editor.dispatch({ selection: { anchor: text.length } });
  const body = vi.spyOn(outline, "bodyOf");
  const read = vi.spyOn(outline, "headingsWithin");
  const returned = renderHook((enabled: boolean) => useOutline("a.md", enabled), { initialProps: false });
  expect(returned.result.current).toBeUndefined();
  expect(body).not.toHaveBeenCalled();
  returned.rerender(true);
  expect(returned.result.current).toEqual(first.result.current);
  expect(body).not.toHaveBeenCalled();
  expect(read).not.toHaveBeenCalled();
});

test.each(["첫째", "둘째"])("the first return after loading reuses only the same text: %s", (title) => {
  const key = noteKey("a.md");
  const doc = closedDoc("a.md", key, { kind: "note" });
  useDocuments.setState({ docs: { [doc.id]: { ...doc, state: "Loading" } } });
  const open = () =>
    renderHook(() => useOutline(key.path, true), {
      wrapper: ({ children }) => (
        <>
          <EditorHost docKey={key} />
          {children}
        </>
      ),
    });
  const first = open();
  expect(first.result.current).toBeUndefined();
  const read = vi.spyOn(outline, "headingsWithin");
  const prefix = "---\ntitle: 노트\n---\n\n";
  const text = (heading: string) => `${prefix}# ${heading}\n`;
  // The store notifies the outline before EditorHost installs its own immutable lines.
  act(() => holdNote(key.path, text("첫째")));
  expect(first.result.current).toEqual([{ level: 1, text: "첫째", at: prefix.length }]);
  expect(activeEditors.get(doc.id)!.state.doc).not.toBe(read.mock.calls[0]![0].note.doc);
  first.unmount();
  if (title !== "첫째") holdNote(key.path, text(title));
  read.mockClear();
  const returned = open();
  expect(returned.result.current).toEqual([{ level: 1, text: title, at: prefix.length }]);
  expect(read).toHaveBeenCalledTimes(title === "첫째" ? 0 : 1);
});

test.each(["debounce", "slice"])("closing during a pending %s clears the outline on reopen", (pending) => {
  vi.useFakeTimers();
  holdNote("a.md", "# 첫째\n");
  const view = renderHook(() => useOutline("a.md", true));
  expect(view.result.current?.[0]?.text).toBe("첫째");
  const read = vi.spyOn(outline, "headingsWithin");
  act(() => holdNote("a.md", "# 둘째\n"));
  if (pending === "slice") {
    read.mockReturnValueOnce(undefined);
    act(() => void vi.advanceTimersByTime(300));
    expect(read).toHaveBeenCalledTimes(1);
  }
  read.mockClear();
  act(() => useDocuments.setState({ docs: {} }));
  expect(view.result.current).toBeUndefined();
  act(() => void vi.advanceTimersByTime(300));
  expect(read).not.toHaveBeenCalled();
  act(() => holdNote("a.md", "# 셋째\n"));
  expect(view.result.current?.[0]?.text).toBe("셋째");
  expect(read).toHaveBeenCalledTimes(1);
});

test("an edit of the same length gets a new outline after 300ms of rest", () => {
  vi.useFakeTimers();
  const editor = showNote("# 첫째\n");
  const view = renderHook(() => useOutline("a.md", true));
  expect(view.result.current?.[0]?.text).toBe("첫째");
  const read = vi.spyOn(outline, "headingsWithin");
  act(() => {
    editor.dispatch({ changes: { from: 2, to: 4, insert: "둘째" } });
    holdNote("a.md", editor.state.doc.toString());
  });
  act(() => void vi.advanceTimersByTime(299));
  expect(read).not.toHaveBeenCalled();
  act(() => void vi.advanceTimersByTime(1));
  expect(view.result.current?.[0]?.text).toBe("둘째");
  expect(read).toHaveBeenCalledTimes(1);
});

test("leaving mid-parse cancels the next slice and returning reads the unfinished document", () => {
  vi.useFakeTimers();
  showNote("# 첫째\n");
  const read = vi.spyOn(outline, "headingsWithin").mockReturnValueOnce(undefined);
  const first = renderHook(() => useOutline("a.md", true));
  expect(first.result.current).toBeUndefined();
  first.unmount();
  act(() => void vi.advanceTimersByTime(1));
  expect(read).toHaveBeenCalledTimes(1);
  const returned = renderHook(() => useOutline("a.md", true));
  expect(returned.result.current?.[0]?.text).toBe("첫째");
  expect(read).toHaveBeenCalledTimes(2);
});

test("a different Markdown parser can change the headings of the same document", () => {
  const editor = showNote("# 첫째\n");
  const first = renderHook(() => useOutline("a.md", true));
  expect(first.result.current?.[0]?.text).toBe("첫째");
  first.unmount();
  const extensions = markdown({ extensions: { remove: ["ATXHeading"] } });
  editor.setState(EditorState.create({ doc: editor.state.doc, extensions }));
  const returned = renderHook(() => useOutline("a.md", true));
  expect(returned.result.current).toEqual([]);
  returned.unmount();

  // An empty outline is also a completed parse.
  const read = vi.spyOn(outline, "headingsWithin");
  expect(renderHook(() => useOutline("a.md", true)).result.current).toEqual([]);
  expect(read).not.toHaveBeenCalled();
});

test("headings totalling more than 64K characters are shown but not retained across visits", async () => {
  const title = "가".repeat(33 * 1024);
  showNote(`# ${title}\n## ${title}\n`);
  const first = renderHook(() => useOutline("a.md", true));
  await waitFor(() => expect(first.result.current).toHaveLength(2));
  first.unmount();
  const read = vi.spyOn(outline, "headingsWithin");
  const returned = renderHook(() => useOutline("a.md", true));
  expect(read).toHaveBeenCalled();
  await waitFor(() => expect(returned.result.current).toHaveLength(2));
});

test("100 keys compute nothing, and 300ms of rest computes once", () => {
  vi.useFakeTimers();
  holdNote("a.md", "# 첫째\n");
  const read = vi.spyOn(outline, "headingsWithin");
  const view = renderHook(() => useOutline("a.md", true));
  expect(view.result.current?.map((h) => h.text)).toEqual(["첫째"]);
  read.mockClear();
  for (let i = 1; i <= 100; i++) {
    act(() => holdNote("a.md", `# 첫째${"가".repeat(i)}\n`));
    act(() => void vi.advanceTimersByTime(10));
  }
  expect(read).not.toHaveBeenCalled();
  act(() => void vi.advanceTimersByTime(300));
  expect(read).toHaveBeenCalledTimes(1);
  expect(view.result.current?.[0]?.text).toBe(`첫째${"가".repeat(100)}`);
});

test("a heading further than 100KB from what the editor shows is found", async () => {
  const text = `# 처음\n\n${"본문 한 줄입니다.\n\n".repeat(12_000)}## 아주 먼 곳\n`;
  expect(text.indexOf("## 아주")).toBeGreaterThan(100_000);
  holdNote("a.md", text);
  const editor = new EditorView({
    state: EditorState.create({ doc: text, extensions: markdown({ base: markdownLanguage }) }),
  });
  activeEditors.set("a.md", editor);
  const view = renderHook(() => useOutline("a.md", true));
  await waitFor(() => expect(view.result.current?.map((h) => h.text)).toEqual(["처음", "아주 먼 곳"]), {
    timeout: 20_000,
  });
  editor.destroy();
});

test("a long parse gives the window back between pieces, and typing meanwhile starts the 300ms again", () => {
  vi.useFakeTimers();
  // A clock that runs on with every look: each piece reaches its limit after a block or two.
  let clock = 0;
  vi.spyOn(Date, "now").mockImplementation(() => (clock += 10));
  const text = "## 제목\n\n글\n\n".repeat(400);
  holdNote("a.md", text);
  const read = vi.spyOn(outline, "headingsWithin");
  const view = renderHook(() => useOutline("a.md", true));
  expect(view.result.current).toBeUndefined();
  act(() => void vi.advanceTimersToNextTimer());
  expect(read.mock.calls.length).toBeGreaterThan(1);
  expect(view.result.current).toBeUndefined();

  act(() => holdNote("a.md", `${text}## 끝\n`));
  const before = read.mock.calls.length;
  act(() => void vi.advanceTimersByTime(299));
  expect(read).toHaveBeenCalledTimes(before);
  act(() => void vi.runAllTimers());
  expect(view.result.current).toHaveLength(401);
});

test("a key typed into the note does not draw the note view again", async () => {
  const wire = new NotesWire();
  wire.docs.write(noteKey("a.md"), "# 첫째\n");
  let drawn = 0;
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId="main" />
        <Profiler id="note" onRender={() => drawn++}>
          <NoteView path="a.md" onOpen={() => {}} />
        </Profiler>
      </RpcProvider>
    </TooltipProvider>,
  );
  const box = await screen.findByRole("textbox", { name: "노트 편집기" });
  await waitFor(() => expect(box).toHaveAttribute("aria-readonly", "false"));
  await screen.findByRole("heading", { name: "목차 1" });
  const editor = EditorView.findFromDOM(box)!;
  const type = () => act(() => editor.dispatch({ changes: { from: editor.state.doc.length, insert: "가" } }));
  // The first keys turn the document from saved to edited.
  for (let i = 0; i < 3; i++) type();
  const before = drawn;
  for (let i = 0; i < 100; i++) type();
  expect(useDocuments.getState().find(noteKey("a.md"))?.text).toContain("가".repeat(103));
  expect(drawn).toBe(before);
});

test("the preview of the former note is not shown for the next one", async () => {
  const wire = new NotesWire();
  wire.docs.write(noteKey("a.md"), "alpha\n");
  wire.docs.write(noteKey("b.md"), "beta\n");
  wire.handlers["notes.render"] = ({ path }) =>
    path === "a.md" ? { html: "<p>앞 노트의 미리보기</p>", mermaid: [] } : new Promise(() => {});
  const view = (path: string) => (
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId="popout-note" />
        <NoteView path={path} popout onOpen={() => {}} />
      </RpcProvider>
    </TooltipProvider>
  );
  const shown = render(view("a.md"));
  await userEvent.click(await screen.findByRole("button", { name: "미리보기 분할" }));
  await screen.findByText("앞 노트의 미리보기");
  shown.rerender(view("b.md"));
  expect(screen.queryByText("앞 노트의 미리보기")).toBeNull();
});
