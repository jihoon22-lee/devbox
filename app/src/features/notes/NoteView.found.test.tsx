import { redoDepth, undo, undoDepth } from "@codemirror/commands";
import { forceParsing } from "@codemirror/language";
import { getSearchQuery } from "@codemirror/search";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider, useToasts } from "../../ui";
import { rowOpener } from "../../workbench/menus";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { changeValue, useRowChanges } from "./database/rowChanges";
import { drawnAt, hiddenFolds } from "./editor/blocks";
import { foldAt, folding } from "./editor/folds";
import { NoteView } from "./NoteView";
import { noteKey, noteTarget } from "./notePaths";
import { openNoteResult, requestPlace, usePlaces } from "./notePlace";
import { useNoteViews } from "./noteViews";
import { NotesSession } from "./session";
import { showNotes } from "./test-pane";
import { databasePage, drawLines, NotesWire } from "./test-wire";
import { useNoteList } from "./useNoteList";
import * as places from "./viewPlace";
// Load the editor code up front. The document and its selection still load asynchronously.
import "./NoteBody";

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
  resetWorkbench();
  useNoteList.setState(useNoteList.getInitialState());
  localStorage.clear();
  useNoteViews.setState({ modes: {}, failed: {}, last: "edit", wide: false });
  usePlaces.setState({ places: {} });
  useToasts.setState({ items: [] });
  wire = new NotesWire();
  wire.handlers["system.info"] = () => ({ notesVaultReal: "/v" });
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

test("a board move waiting on save cannot follow a search hit across a rename and a lease transfer", async () => {
  const next = noteKey("renamed.md");
  const docs = useDocuments.getState;
  const saved = text + "까지";
  let resume!: () => void;
  const reply = new Promise<void>((resolve) => {
    resume = resolve;
  });
  const call = wire.docs.call.bind(wire.docs);
  vi.spyOn(wire.docs, "call").mockImplementation(async (method, params) => {
    const result = await call(method, params);
    if (method === "documents.save") await reply;
    return result;
  });
  showNotes(wire);
  act(() => void openTarget(noteTarget(path)));
  const view = await editor();
  const { leaseId, diskRev } = docs().find(key)!;
  act(() => view.dispatch({ changes: { from: text.length, insert: "까지" }, userEvent: "input.type" }));
  // Moving a card without a row ID must first save its note and verify the revision.
  const move = changeValue(
    wire.client,
    {
      database: { id: "ops", path: "board.md", fieldsRev: "one" },
      view: "board",
      row: null,
      path,
      title: "첫째",
      field: { type: "status", key: "state", name: "상태" },
      was: "doing",
      value: "done",
      evidence: { path, database: "ops", revision: diskRev!.hash },
    },
    vi.fn(),
  );
  try {
    await waitFor(() => expect(wire.docs.count("documents.save")).toBe(1));
    expect(docs().find(key)?.state).toBe("Saving");
    act(() => openNoteResult({ path, found }));
    expect(view.state.selection.main.toJSON()).toEqual({ anchor: found.atUtf16, head: found.atUtf16 + 3 });
    expect(view.state.doc.toString()).toBe(saved);
    act(() => {
      wire.docs.move(key, next);
      wire.docs.write(key, "다른 카드");
      wire.emit("documents.moved", { from: key, to: next });
    });
    const peer = await call("documents.take", { key: next, policy: { kind: "note" }, windowId: "other" });
    expect(peer.text).toBe(saved);
    await act(async () => {
      wire.emit("documents.lease_lost", { key: next, leaseId: leaseId! }, "3");
      resume();
      await move;
      await docs().settled();
    });
    expect(docs().find(next)).toMatchObject({ state: "ReadOnly", text: saved });
    expect([...wire.docs.leases.keys()]).toEqual([peer.leaseId]);
    await call("documents.journal", { leaseId: peer.leaseId!, baseRev: peer.rev, seq: 1, text: "다른 창의 초안" });
    await act(async () => {
      docs().take(next);
      await docs().settled();
    });
    expect(docs().find(next)).toMatchObject({ text: saved, recovery: { text: "다른 창의 초안" } });
    expect([...wire.docs.leases.values()]).toMatchObject([{ key: next, window: "main" }]);
    expect(wire.docs.count("documents.save")).toBe(1);
    expect(wire.requests("notes.row_update")).toHaveLength(0);
    expect(Object.values(useRowChanges.getState().changes)).toMatchObject([
      { path, state: "unsure", value: "done", needsRead: true },
    ]);
    expect((await call("documents.read", { key })).text).toBe("다른 카드");
    expect(usePlaces.getState().places).toEqual({});
  } finally {
    resume();
    await move;
    useRowChanges.setState({ changes: {} });
  }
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

test("a stale result leaves the find field the user returned to alone", async () => {
  show();
  const view = await editor();
  ask({ atUtf16: 0, text: "다른 글" });
  const input = view.dom.querySelector<HTMLInputElement>(".cm-search input")!;
  view.focus();
  act(() => {
    requestPlace(path, { found: { ...found, atUtf16: 0 } });
    input.focus();
  });
  expect(input).toHaveFocus();
  expect(input).toHaveValue("다른 글");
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

test.each(["- 위", "> 위"])("a table attached to %s keeps both ends of the match", async (prefix) => {
  const table = prefix + "\n| 항목 | 값 |\n|---|---|\n| 작업 | 재시작 |\n";
  const atUtf16 = table.indexOf(found.text);
  wire.docs.write(key, table);
  requestPlace(path, { found: { ...found, atUtf16 } });
  show();
  const view = await editor();
  await waitFor(() => expect(view.dom.querySelector(".cm-note-reason")).toHaveTextContent("윗글"));
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: atUtf16, head: atUtf16 + found.text.length });
  unchanged(view, table);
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

test("a tree opening supersedes a search while the reader waits for its drawing", async () => {
  useNoteViews.setState({ last: "read" });
  const showPlace = vi.spyOn(places, "showPlace");
  let draw!: () => void;
  wire.handlers["notes.render"] = (params) =>
    new Promise((resolve) => {
      draw = () => resolve(drawLines(params));
    });
  showNotes(wire);
  act(() => openNoteResult({ path, found }));
  await waitFor(() => expect(draw).toBeDefined());
  act(() => rowOpener(noteTarget(path)).onClick());
  await act(async () => draw());
  await waitFor(() => expect(screen.getByRole("region", { name: "읽기" })).toHaveTextContent("데몬 재시작"));
  expect(showPlace.mock.calls.some((call) => call[3].pos === found.atUtf16)).toBe(false);
  unchanged(await editor());
});

test("a failed drawing drops the hit before a retry", async () => {
  useNoteViews.setState({ last: "read" });
  wire.handlers["notes.render"] = () => {
    throw new RpcError("notes.too_large", { limit: 1 });
  };
  requestPlace(path, { found });
  show();
  const alert = await screen.findByText(/^노트가 너무 크거나 복잡해 처리하지 못했습니다/);
  const retry = within(alert).getByRole("button", { name: "다시 시도" });
  expect(usePlaces.getState().places).toEqual({});
  wire.handlers["notes.render"] = drawLines;
  fireEvent.click(retry);
  await waitFor(() => expect(screen.getByRole("region", { name: "읽기" })).toHaveTextContent("데몬 재시작"));
  unchanged(await editor());
});

test.each(["manual", "automatic"])("%s retry after connection loss respects the document identity", async (retry) => {
  wire.docs.failing.set("documents.claim", "connection_lost");
  requestPlace(path, { found });
  show();
  await waitFor(() => expect(wire.docs.count("documents.claim")).toBeGreaterThan(0));
  const button = await screen.findByRole("button", { name: "다시 시도" });
  const docs = useDocuments.getState();
  const id = docs.find(key)!.id;
  wire.docs.failing.clear();
  if (retry === "manual") fireEvent.click(button);
  else act(() => docs.dispatch(id, { type: "reconnected" }));
  const view = await editor();
  if (retry === "manual") expect(view.state.selection.main.empty).toBe(true);
  else expect(view.state.selection.main.toJSON()).toEqual({ anchor: found.atUtf16, head: found.atUtf16 + 3 });
  unchanged(view);
});

function holdClaim() {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => {
    release = resolve;
  });
  const call = wire.docs.call.bind(wire.docs);
  vi.spyOn(wire.docs, "call").mockImplementation(async (name, params) => {
    const reply = await call(name, params);
    if (name === "documents.claim") await wait;
    return reply;
  });
  return release;
}

test("double-clicking a search result promotes it with its pending hit", async () => {
  wire.handlers["search.notes"] = () => ({
    rev: "1",
    truncated: false,
    items: [{ path, title: "첫째", snippet: text, rangesUtf16: [], found }],
  });
  showNotes(wire);
  fireEvent.change(await screen.findByRole("searchbox", { name: "노트 찾기" }), { target: { value: found.text } });
  const row = await screen.findByRole("button", { name: "첫째 보관함" });
  const release = holdClaim();
  await userEvent.dblClick(row);
  expect(useWorkbench.getState().layout.tabs.some((tab) => tab.preview)).toBe(false);
  await act(async () => release());
  const view = await editor();
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: found.atUtf16, head: found.atUtf16 + 3 });
  expect(view.hasFocus).toBe(true);
  unchanged(view);
});

test.each(["selection", "redraw"])("cell focus respects a new destination after %s", async (step) => {
  const table = "글\n\n| 항목 | 값 |\n|---|---|\n| 작업 | 재시작 |\n";
  wire.docs.write(key, table);
  showNotes(wire);
  act(() => void openTarget(noteTarget(path)));
  const view = await editor();
  act(() => void forceParsing(view, table.length, 5000));
  const atUtf16 = table.indexOf(found.text);
  const input = screen.getByRole("searchbox", { name: "노트 찾기" });
  act(() => openNoteResult({ path, found: { ...found, atUtf16 } }));
  if (step === "redraw") await Promise.resolve();
  input.focus();
  await act(async () => Promise.resolve());
  expect(input).toHaveFocus();
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: atUtf16, head: atUtf16 + found.text.length });
  unchanged(view, table);
});

test.each(["match", "stale", "table"])("a late %s leaves typing in the list search field", async (kind) => {
  const original = kind === "table" ? "글\n\n| 항목 | 값 |\n|---|---|\n| 작업 | 재시작 |\n" : text;
  const atUtf16 = kind === "stale" ? 0 : original.indexOf(found.text);
  wire.docs.write(key, original);
  showNotes(wire);
  const input = await screen.findByRole("searchbox", { name: "노트 찾기" });
  const release = holdClaim();
  act(() => openNoteResult({ path, found: { ...found, atUtf16 } }));
  await waitFor(() => expect(wire.docs.count("documents.claim")).toBe(1));
  input.focus();
  await act(async () => release());
  const view = await editor();
  expect(input).toHaveFocus();
  await userEvent.keyboard("x");
  expect(input).toHaveValue("x");
  if (kind === "stale") {
    expect(view.state.selection.main.head).toBe(0);
    expect(view.dom.querySelector(".cm-search input")).toBeNull();
  } else expect(view.state.selection.main.toJSON()).toEqual({ anchor: atUtf16, head: atUtf16 + found.text.length });
  unchanged(view, original);
});

test("opening matching and stale results preserves an edited database page and its undo", async () => {
  const original = text + '\n~~~devbox-db\n{"id":"ops"}\n~~~';
  wire.docs.write(key, original);
  wire.handlers["notes.database_view"] = ({ view }) => databasePage(path, view);
  showNotes(wire);
  act(() => void openTarget(noteTarget(path)));
  const view = await editor();
  await screen.findByRole("grid");
  act(() => view.dispatch({ changes: { from: 0, insert: "앞" }, userEvent: "input.type" }));
  const doc = useDocuments.getState().find(key);
  expect(doc).toMatchObject({ editSeq: 1, savedSeq: 0 });
  const host = view.dom.querySelector("[data-database-host]");
  expect(host).toBeTruthy();
  for (const atUtf16 of [found.atUtf16 + 1, found.atUtf16]) {
    act(() => openNoteResult({ path, found: { ...found, atUtf16 } }));
    expect(view.state.selection.main.from).toBe(atUtf16 === found.atUtf16 ? 0 : atUtf16);
    expect(view.dom.querySelector("[data-database-host]")).toBe(host);
    expect(useDocuments.getState().find(key)).toBe(doc);
    expect(wire.docs.count("documents.save")).toBe(0);
    expect(wire.docs.count("documents.journal")).toBe(0);
    expect(undoDepth(view.state)).toBe(1);
    expect(redoDepth(view.state)).toBe(0);
  }
  act(() => void undo(view));
  expect(view.state.doc.toString()).toBe(original);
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

test("a property hit waits for a delayed row lookup before offering source", async () => {
  const note = "---\ndevbox-row: ops/a\ntags: 운영\n---\n본문";
  let release!: () => void;
  const pending = new Promise<void>((resolve) => {
    release = resolve;
  });
  wire.handlers["notes.row"] = async () => {
    await pending;
    return {
      rev: "1",
      database: "ops",
      page: { path: "ops.md", title: "목록" },
      problem: null,
      definition: { id: "ops", fieldsRev: "a", fields: [], views: [] },
      row: { id: "a", path, title: "행", cells: {}, problem: null },
    };
  };
  wire.docs.write(key, note);
  const atUtf16 = note.indexOf("운영");
  requestPlace(path, { found: { atUtf16, text: "운영" } });
  show();
  const view = await editor();
  await waitFor(() => expect(wire.requests("notes.row")).toHaveLength(1));
  expect(usePlaces.getState().places[path]).toBeDefined();
  await act(async () => release());
  expect(await screen.findByRole("button", { name: "원문으로 보기" })).toBeEnabled();
  act(() => view.dispatch({ changes: { from: atUtf16, insert: "x" }, userEvent: "input.type" }));
  unchanged(view, note);
});
