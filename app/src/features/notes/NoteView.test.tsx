import { undo } from "@codemirror/commands";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider } from "../../ui";
import { keyId, memoryJournal, type OfflineJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { noteHost } from "./editor/guard";
import { insertRelated } from "./linkRelated";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { NotesSession } from "./session";
import { drawLines, NotesWire } from "./test-wire";
import * as places from "./viewPlace";
// Keep Vite's first transform of the editor outside the wait for an editable note.
import "./NoteBody";

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const external = vi.hoisted(() => ({ openExternal: vi.fn(async () => {}) }));
vi.mock("../../shell/external", () => external);

// The edit view of a note breaks on this word.
const BREAKS = "깨짐";
vi.mock("./editor", async (original) => {
  const { editLayer } = await original<{ editLayer: Extension }>();
  const { listener } = await vi.importActual<typeof import("./editor/guard")>("./editor/guard");
  const broken = listener(({ state }) => {
    if (state.doc.toString().includes(BREAKS)) throw new Error("broken on purpose");
  });
  return { editLayer: [editLayer, broken] };
});

let wire: NotesWire;
/** One for the test: another one would begin the session anew. */
let journal: OfflineJournal;
beforeEach(() => {
  localStorage.clear();
  for (const mock of [opened, openedTarget, external.openExternal]) mock.mockClear();
  useNoteViews.setState({ modes: {}, failed: {}, last: "edit", wide: false });
  wire = new NotesWire();
  journal = memoryJournal();
  wire.handlers["notes.render"] = drawLines;
  wire.docs.write(noteKey("a.md"), "첫 글");
  wire.docs.write(noteKey("b.md"), "다른 글");
});
afterEach(cleanup);

const opened = vi.fn();
const openedTarget = vi.fn();
const screenOf = (path?: string) => (
  <TooltipProvider>
    <RpcProvider client={wire.client}>
      <NotesSession journal={journal} windowId="main" />
      {path && <NoteView path={path} onOpen={opened} onOpenTarget={openedTarget} />}
      <ToastHost />
    </RpcProvider>
  </TooltipProvider>
);
const button = (name: string) => screen.getByRole("button", { name });
const view = (name: string) => within(screen.getByRole("group", { name: "노트 보기" })).getByRole("button", { name });
const chosen = () => ["편집", "원문", "읽기"].filter((name) => view(name).getAttribute("aria-pressed") === "true");
const editor = () => screen.getByRole("textbox", { name: "노트 편집기", hidden: true });
const page = () => screen.queryByRole("region", { name: "읽기" });
const editable = () => waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
async function read() {
  fireEvent.click(view("읽기"));
  await waitFor(() => expect(page()).toHaveTextContent(/./));
}

test("the view of one note is its own; a note not opened yet takes the last one", async () => {
  const { rerender } = render(screenOf("a.md"));
  await editable();
  fireEvent.click(view("원문"));
  rerender(screenOf("b.md"));
  await waitFor(() => expect(editor()).toHaveTextContent("다른 글"));
  expect(chosen()).toEqual(["원문"]);
  await read();
  rerender(screenOf("a.md"));
  await waitFor(() => expect(editor()).toHaveTextContent("첫 글"));
  expect(chosen()).toEqual(["원문"]);
  expect(page()).toBeNull();
});

test.each([32, 96])(
  "the first read starts before measuring the editor and leaves focus there during composition (%i KiB)",
  async (kiB) => {
    const source = `${"a".repeat(127)}\n`.repeat(kiB * 8);
    wire.docs.write(noteKey("a.md"), source);
    const draw = vi.fn(() => ({ html: "<p>한</p>", mermaid: [] }));
    wire.handlers["notes.render"] = draw;
    render(screenOf("a.md"));
    await editable();
    const shown = EditorView.findFromDOM(editor())!;
    act(() => shown.focus());
    fireEvent.compositionStart(editor());
    act(() => shown.dispatch({ changes: { from: 0, to: 3, insert: "한" }, userEvent: "input.type.compose" }));
    expect(draw).not.toHaveBeenCalled();
    const place = vi.spyOn(places, "editorPlace");
    try {
      await act(async () => {
        fireEvent.click(view("읽기"));
      });
      expect(place).toHaveBeenCalled();
      expect(draw).toHaveBeenCalledBefore(place);
      expect(draw).toHaveBeenCalledExactlyOnceWith({ path: "a.md", text: "한" + source.slice(3) });
      expect(page()).toBeNull();
      expect(editor()).toHaveFocus();
    } finally {
      place.mockRestore();
      fireEvent.compositionEnd(editor());
    }
    await waitFor(() => expect(page()).toHaveFocus());
    expect(page()).toHaveTextContent("한");
    expect(draw).toHaveBeenCalledTimes(1);
  },
);

test("the editor stays on the screen until the drawing is there, with what is typed meanwhile", async () => {
  let answer = () => {};
  wire.handlers["notes.render"] = (params) =>
    new Promise((resolve) => {
      answer = () => resolve(drawLines(params));
    });
  render(screenOf("a.md"));
  await editable();
  fireEvent.click(view("읽기"));
  expect(chosen()).toEqual(["읽기"]);
  await waitFor(() => expect(wire.requests("notes.render")).toEqual([{ path: "a.md", text: "첫 글" }]));
  expect(page()).toBeNull();
  expect(editor()).toBeVisible();
  const shown = EditorView.findFromDOM(editor()) as EditorView;
  act(() => shown.dispatch({ changes: { from: 3, insert: "과 더" } }));
  answer();
  await waitFor(() => expect(page()).not.toBeNull());
  expect(editor()).not.toBeVisible();
  await waitFor(() => expect(wire.requests("notes.render")).toHaveLength(2));
  answer();
  await waitFor(() => expect(page()).toHaveTextContent("첫 글과 더"));
});

test("reading has no preview beside it and no sub-page; both are back in the editor", async () => {
  render(screenOf("a.md"));
  await editable();
  const split = () => button("미리보기 분할");
  if (split().getAttribute("aria-pressed") !== "true") fireEvent.click(split());
  expect(screen.getByRole("region", { name: "미리보기" })).toBeInTheDocument();
  expect(button("하위 페이지 추가")).toBeEnabled();
  await read();
  expect(split()).toBeDisabled();
  expect(split()).toHaveAttribute("aria-pressed", "false");
  expect(screen.queryByRole("region", { name: "미리보기" })).toBeNull();
  expect(button("하위 페이지 추가")).toBeDisabled();
  expect(button("하위 페이지 추가")).toHaveAttribute("title", "편집이나 원문 보기에서 넣을 수 있습니다.");
  fireEvent.click(view("편집"));
  expect(split()).toHaveAttribute("aria-pressed", "true");
  expect(screen.getByRole("region", { name: "미리보기" })).toBeInTheDocument();
  expect(button("하위 페이지 추가")).toBeEnabled();
  fireEvent.click(split());
});

test("a note whose text could not be read has no views", async () => {
  wire.docs.readOnlyFiles.set(keyId(noteKey("a.md")), { reason: "too_large" });
  render(screenOf("a.md"));
  await waitFor(() => expect(view("편집")).toBeDisabled());
  for (const name of ["편집", "원문", "읽기"]) {
    expect(view(name)).toBeDisabled();
    expect(view(name)).toHaveAttribute("title", "노트가 2 MiB를 넘어 읽기 전용으로 엽니다.");
  }
  expect(page()).toBeNull();
});

test("without the daemon a note cannot be taken to [읽기], and one that is read stays", async () => {
  const { rerender } = render(screenOf("a.md"));
  await editable();
  await read();
  rerender(screenOf("b.md"));
  await editable();
  fireEvent.click(view("편집"));
  act(() => wire.close());
  await waitFor(() => expect(view("읽기")).toBeDisabled());
  expect(view("읽기")).toHaveAttribute("title", "데몬에 연결되면 볼 수 있습니다.");
  expect(view("원문")).toBeEnabled();
  rerender(screenOf("a.md"));
  expect(chosen()).toEqual(["읽기"]);
  expect(view("읽기")).toBeEnabled();
});

test("an edit view that throws gives the source until the note is closed and opened again", async () => {
  const { rerender } = render(screenOf("a.md"));
  await editable();
  expect(chosen()).toEqual(["편집"]);
  const console_ = vi.spyOn(console, "error").mockImplementation(() => {});
  const shown = EditorView.findFromDOM(editor()) as EditorView;
  act(() => shown.dispatch({ changes: { from: 0, insert: `${BREAKS} ` } }));
  const banner =
    "편집 보기에서 오류가 나 원문으로 바꿨습니다. 글은 그대로입니다. 노트를 닫았다 다시 열면 편집 보기를 다시 씁니다.";
  expect(await screen.findByText(banner)).toBeInTheDocument();
  console_.mockRestore();
  expect(chosen()).toEqual(["원문"]);
  expect(view("편집")).toBeDisabled();
  expect(view("편집")).toHaveAttribute("title", banner);
  expect(shown.state.doc.toString()).toBe(`${BREAKS} 첫 글`);
  const id = useDocuments.getState().find(noteKey("a.md"))!.id;
  act(() => {
    shown.dispatch({ selection: { anchor: shown.state.doc.length } });
    expect(insertRelated(id, { link: { kind: "project", id: "p1" }, name: "작업", detail: "" })).toBeUndefined();
    expect(shown.state.doc.toString()).toBe(`${BREAKS} 첫 글[작업](devbox:project/p1)`);
    undo(shown);
  });
  expect(shown.state.doc.toString()).toBe(`${BREAKS} 첫 글`);
  await read();
  fireEvent.click(view("원문"));
  act(() => shown.dispatch({ changes: { from: 0, to: BREAKS.length + 1, insert: "고친 " } }));
  await waitFor(() => expect(wire.docs.files.get(keyId(noteKey("a.md")))?.text).toBe("고친 첫 글"), { timeout: 5000 });
  rerender(screenOf());
  await act(async () => {
    expect(await useDocuments.getState().closeSafely(noteKey("a.md"))).toBe(true);
  });
  rerender(screenOf("a.md"));
  await editable();
  expect(screen.queryByText(banner)).toBeNull();
  fireEvent.click(view("편집"));
  expect(chosen()).toEqual(["편집"]);
});

test("a link of the editor goes to the browser, to a note or to what Devbox has", async () => {
  wire.handlers["notes.resolve"] = () => ({ paths: ["b.md"], ambiguous: false });
  wire.handlers["runtime.get"] = () => ({});
  render(screenOf("a.md"));
  await editable();
  const { follow } = EditorView.findFromDOM(editor())?.state.facet(noteHost) ?? {};
  act(() => follow?.({ kind: "web", href: "https://e.com/a" }));
  expect(external.openExternal.mock.calls).toEqual([["https://e.com/a"]]);
  act(() => follow?.({ kind: "wiki", target: "다른" }));
  await waitFor(() => expect(opened).toHaveBeenCalledWith("b.md"));
  expect(wire.requests("notes.resolve")).toEqual([{ target: "다른", kind: "wiki", from: "a.md" }]);
  act(() => follow?.({ kind: "devbox", link: { kind: "run", id: "0a" } }));
  await waitFor(() => expect(openedTarget).toHaveBeenCalledWith({ kind: "run", id: "0a" }));
  expect(external.openExternal).toHaveBeenCalledTimes(1);
});
