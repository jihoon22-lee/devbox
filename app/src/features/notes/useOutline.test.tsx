import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, render, renderHook, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Profiler } from "react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { activeEditors } from "../documents/editorStates";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import * as outline from "./outline";
import { NotesSession } from "./session";
import { holdNote, NotesWire } from "./test-wire";
import { useOutline } from "./useOutline";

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
