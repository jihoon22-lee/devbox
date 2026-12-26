import { undoDepth } from "@codemirror/commands";
import { forceParsing } from "@codemirror/language";
import { getSearchQuery } from "@codemirror/search";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider, useToasts } from "../../ui";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { drawnAt, hiddenFolds } from "./editor/blocks";
import { foldAt, folding } from "./editor/folds";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import { requestPlace, usePlaces } from "./notePlace";
import { useNoteViews } from "./noteViews";
import { NotesSession } from "./session";
import { drawLines, NotesWire } from "./test-wire";
import * as places from "./viewPlace";

vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const path = "a.md";
const key = noteKey(path);
const text = "# 첫째\n\n데몬 재시작\n\n끝";
const found = { atUtf16: text.indexOf("재시작"), text: "재시작" };
let wire: NotesWire;
beforeEach(() => {
  localStorage.clear();
  useNoteViews.setState({ modes: {}, failed: {}, last: "edit", wide: false });
  usePlaces.setState({ places: {} });
  useToasts.setState({ items: [] });
  wire = new NotesWire();
  wire.handlers["notes.render"] = drawLines;
  wire.docs.write(key, text);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function show() {
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId="main" />
        <NoteView path={path} onOpen={() => {}} />
        <ToastHost />
      </RpcProvider>
    </TooltipProvider>,
  );
}
async function editor() {
  const box = await screen.findByRole("textbox", { name: "노트 편집기", hidden: true });
  const view = EditorView.findFromDOM(box)!;
  await waitFor(() => expect(view.state.doc.length).toBeGreaterThan(0));
  return view;
}
function unchanged(view: EditorView, original = text) {
  expect(view.state.doc.toString()).toBe(original);
  expect(undoDepth(view.state)).toBe(0);
  expect(useDocuments.getState().find(key)).toMatchObject({ text: original, editSeq: 0 });
  expect(wire.docs.count("documents.save")).toBe(0);
  expect(wire.docs.count("documents.journal")).toBe(0);
  expect(usePlaces.getState().places).toEqual({});
}
const ask = (hit = found) => act(() => requestPlace(path, { found: hit }));

test.each(["edit", "source"] as const)("selects once after loading in %s and centers without writing", async (last) => {
  const scroll = vi.spyOn(EditorView, "scrollIntoView");
  useNoteViews.setState({ last });
  requestPlace(path, { found });
  show();
  const view = await editor();
  await waitFor(() =>
    expect(view.state.selection.main.toJSON()).toEqual({ anchor: found.atUtf16, head: found.atUtf16 + 3 }),
  );
  expect(view.hasFocus).toBe(true);
  expect(scroll).toHaveBeenCalledWith(view.state.selection.main, { y: "center" });
  expect(scroll).toHaveBeenCalledTimes(1);
  unchanged(view);
});

test("an existing edit and its undo survive a match and a stale hit still present elsewhere", async () => {
  show();
  const view = await editor();
  act(() => view.dispatch({ changes: { from: 0, insert: "앞" }, userEvent: "input.type" }));
  const before = view.state;
  const doc = useDocuments.getState().find(key);
  const depth = undoDepth(before);
  expect(depth).toBe(1);
  ask({ ...found, atUtf16: found.atUtf16 + 1 });
  expect(view.state.selection.main.from).toBe(found.atUtf16 + 1);
  const scroll = vi.spyOn(EditorView, "scrollIntoView");
  // The first character can be below the top padding of the editor.
  view.scrollDOM.scrollTop = 10;
  ask();
  expect(view.scrollDOM.scrollTop).toBe(0);
  expect(scroll).toHaveBeenCalledWith(0, { y: "start" });
  expect(view.dom.querySelector(".cm-search input")).toHaveValue("재시작");
  expect(getSearchQuery(view.state).search).toBe("재시작");
  expect(view.state.selection.main.empty).toBe(true);
  expect(view.state.doc).toBe(before.doc);
  expect(undoDepth(view.state)).toBe(depth);
  expect(useDocuments.getState().find(key)).toBe(doc);
});

test("a stale hit fills the find field with the text that matched and makes no draft", async () => {
  requestPlace(path, { found: { atUtf16: 0, text: "C:\\new\n두 줄" } });
  show();
  const view = await editor();
  await waitFor(() => expect(view.dom.querySelector(".cm-search input")).toHaveValue("C:\\\\new\\n두 줄"));
  unchanged(view);
});

test("reading shows the match a third of the way down, or the top with a notice, without selecting", async () => {
  useNoteViews.setState({ last: "read" });
  const showPlace = vi.spyOn(places, "showPlace");
  show();
  const view = await editor();
  const read = await screen.findByRole("region", { name: "읽기" });
  await waitFor(() => expect(read).toHaveTextContent("재시작"));
  vi.spyOn(read, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 320, 300));
  const selection = view.state.selection;
  ask();
  expect(showPlace.mock.calls.at(-1)?.[3]).toEqual({ pos: found.atUtf16, y: 100 });
  read.scrollTop = 90;
  ask({ ...found, atUtf16: 0 });
  expect(await screen.findByText("검색한 뒤 노트가 바뀌어 처음부터 보입니다.")).toBeVisible();
  expect(read.scrollTop).toBe(0);
  expect(read).toBeVisible();
  expect(view.state.selection).toEqual(selection);
  unchanged(view);
});

test("a read-only note selects inside a picture without opening its source", async () => {
  const picture = "글\n\n![재시작](a.png)\n";
  wire.docs.write(key, picture);
  await wire.docs.call("documents.claim", { key, policy: { kind: "note" }, windowId: "other" });
  show();
  const view = await editor();
  act(() => void forceParsing(view, picture.length, 5000));
  const atUtf16 = picture.indexOf("재시작");
  ask({ ...found, atUtf16 });
  expect(view.state.readOnly).toBe(true);
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: atUtf16, head: atUtf16 + 3 });
  expect(drawnAt(view.state, atUtf16)).not.toBeNull();
  unchanged(view, picture);
});

test("a match opens a folded heading", async () => {
  show();
  const view = await editor();
  act(() => void forceParsing(view, text.length, 5000));
  act(() => view.dispatch(folding(view.state, foldAt(view.state, 0)!, true)));
  expect(hiddenFolds(view.state)).toHaveLength(1);
  ask();
  expect(hiddenFolds(view.state)).toEqual([]);
  unchanged(view);
});

test("a match in a table focuses its cell", async () => {
  const table = "글\n\n| 항목 | 값 |\n|---|---|\n| 작업 | 재시작 |\n";
  wire.docs.write(key, table);
  requestPlace(path, { found: { ...found, atUtf16: table.indexOf("재시작") } });
  show();
  const view = await editor();
  await waitFor(() =>
    expect(document.activeElement?.closest(".cm-note-grid [role=textbox]")).toHaveTextContent("재시작"),
  );
  unchanged(view, table);
});

test.each(["missing", "refused"])("a %s note forgets the hit before retry", async (failure) => {
  if (failure === "missing") wire.docs.files.clear();
  else vi.spyOn(wire.docs, "call").mockRejectedValueOnce(new RpcError("documents.too_large"));
  requestPlace(path, { found });
  show();
  const retry = await screen.findByRole("button", { name: failure === "missing" ? "다시 확인" : "다시 시도" });
  expect(usePlaces.getState().places).toEqual({});
  wire.docs.write(key, text);
  fireEvent.click(retry);
  const view = await editor();
  expect(view.state.selection.main.empty).toBe(true);
  unchanged(view);
});
