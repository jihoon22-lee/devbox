import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useCommands } from "../../shell/commands";
import { TooltipProvider, useToasts } from "../../ui";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { NotesCommands } from "./NotesCommands";
import { NotesRoute } from "./NotesRoute";
import { noteTarget } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { noteSelection } from "./test-selection";
import { holdNote, NotesWire } from "./test-wire";
import { listShown, newNoteFolder, useNoteList } from "./useNoteList";

const loadMenu = vi.hoisted(() => vi.fn());
vi.mock(import("./BlockMenu"), async (load) => {
  loadMenu();
  return load();
});

// Preview dependencies probe canvas on import. These tests exercise DOM controls.
vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});

let wire: NotesWire;
beforeEach(() => {
  resetWorkbench();
  window.history.replaceState(null, "", "/notes");
  wire = new NotesWire();
  wire.handlers["notes.daily"] = () => ({ path: "daily/2026-10-24.md", created: true });
  wire.handlers["notes.create"] = () => ({ path: "새 노트.md", rev: { hash: "h", size: 1, mtimeNs: "1", ino: "1" } });
});
afterEach(() => {
  cleanup();
  window.name = "";
  window.history.replaceState(null, "", "/");
});

function show(navigate = vi.fn()) {
  render(
    <RpcProvider client={wire.client}>
      <NotesCommands navigate={navigate} />
    </RpcProvider>,
  );
  return navigate;
}
const ready = () => vi.waitFor(() => expect(wire.client.state).toBe("ready"));

test("Ctrl+Alt+D opens today's daily note in the main window", async () => {
  const navigate = show();
  await act(ready);
  fireEvent.keyDown(window, { code: "KeyD", ctrlKey: true, altKey: true });
  await waitFor(() => expect(noteSelection().path).toBe("daily/2026-10-24.md"));
  expect(wire.requests("notes.daily")).toEqual([{ date: null }]);
  expect(navigate).toHaveBeenCalledTimes(1);
});

test("a popout window leaves the daily and new-note shortcuts to the main window", async () => {
  window.name = "popout-note-61";
  window.history.replaceState(null, "", "/popout/note/a.md");
  const navigate = show();
  await act(ready);
  act(() => noteSelection().select("a.md"));
  for (const id of ["notes.subPage", "notes.related", "notes.blockMenu", "notes.insertBlock"])
    expect(useCommands.getState().items.has(id)).toBe(false);
  fireEvent.keyDown(window, { code: "KeyD", ctrlKey: true, altKey: true });
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  await new Promise((done) => setTimeout(done, 20));
  expect(wire.requests("notes.daily")).toEqual([]);
  expect(wire.requests("notes.create")).toEqual([]);
  expect(navigate).not.toHaveBeenCalled();
});

test("Ctrl+N makes a new note only in the notes section", async () => {
  show();
  await act(ready);
  window.history.replaceState(null, "", "/agents");
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  await new Promise((done) => setTimeout(done, 20));
  expect(wire.requests("notes.create")).toEqual([]);
  window.history.replaceState(null, "", "/notes");
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  await waitFor(() => expect(noteSelection().path).toBe("새 노트.md"));
  expect(wire.requests("notes.create")).toEqual([{ folder: "", title: "새 노트", template: null }]);
});

test("Ctrl+N beside the list makes the note in the chosen folder", async () => {
  const hide = listShown();
  useNoteList.setState({ folder: "운영" });
  show();
  await act(ready);
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  await waitFor(() =>
    expect(wire.requests("notes.create")).toEqual([{ folder: "운영", title: "새 노트", template: null }]),
  );
  hide();
});

test("Ctrl+N uses the revealed folder while the list loads and forgets it on leaving", async () => {
  const frame = (visible: boolean) => (
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <NotesCommands navigate={vi.fn()} />
        <button type="button">다른 위치</button>
        {visible && <NotesRoute />}
      </TooltipProvider>
    </RpcProvider>
  );
  const view = render(frame(false));
  await act(ready);
  useNoteList.getState().reveal("운영");
  view.rerender(frame(true));
  expect(screen.getByText("노트 목록 화면을 여는 중…")).toBeVisible();
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  view.rerender(frame(false));
  const elsewhere = screen.getByRole("button", { name: "다른 위치" });
  elsewhere.focus();
  await act(async () => vi.dynamicImportSettled());
  expect(wire.requests("notes.create")).toEqual([{ folder: "운영", title: "새 노트", template: null }]);
  expect(wire.requests("notes.tree")).toEqual([]);
  expect(useNoteList.getState().folder).toBeUndefined();
  expect(useNoteList.getState().revealed).toBeUndefined();
  expect(elsewhere).toHaveFocus();
  view.rerender(frame(true));
  expect(screen.getByRole("searchbox", { name: "노트 찾기" })).toBeVisible();
  expect(newNoteFolder()).toBe("");
  expect(elsewhere).toHaveFocus();
});

test("favourites follow what the daemon renamed, also a rename heard before the vault was known", async () => {
  localStorage.setItem(
    "devbox.notes",
    JSON.stringify({ version: 1, vaults: { "/v": { favorites: ["a.md", "c.md"], recent: [] } } }),
  );
  let answer = (_info: unknown) => {};
  wire.handlers["system.info"] = () =>
    new Promise((done) => {
      answer = done;
    });
  const favorites = () => JSON.parse(localStorage.getItem("devbox.notes")!).vaults["/v"].favorites;
  show();
  await act(ready);
  await waitFor(() => expect(wire.requests("system.info")).toHaveLength(1));
  act(() =>
    wire.emit("documents.moved", { from: { root: "vault", path: "a.md" }, to: { root: "vault", path: "b.md" } }),
  );
  expect(favorites()).toEqual(["a.md", "c.md"]);
  await act(async () => answer({ notesVaultReal: "/v" }));
  await waitFor(() => expect(favorites()).toEqual(["b.md", "c.md"]));
  act(() =>
    wire.emit("documents.moved", { from: { root: "vault", path: "c.md" }, to: { root: "vault", path: "d.md" } }),
  );
  expect(favorites()).toEqual(["b.md", "d.md"]);
  localStorage.clear();
});

test("the palette waits for the editor before offering a link or creating a sub-page", async () => {
  useNoteViews.setState({ modes: {}, last: "edit" });
  useToasts.setState({ items: [] });
  show();
  await act(ready);
  const command = () => useCommands.getState().items.get("notes.subPage");
  expect(command()).toBeUndefined();
  holdNote("a.md", "x");
  act(() => void openTarget(noteTarget("a.md")));
  expect(command()).toMatchObject({ label: "하위 페이지 추가", pane: true });
  for (const id of ["notes.subPage", "notes.related"]) act(() => useCommands.getState().items.get(id)!.run());
  expect(useToasts.getState().items.map(({ title }) => title)).toEqual([
    expect.stringMatching(/편집기.*다시/),
    expect.stringMatching(/편집기.*다시/),
  ]);
  expect(wire.requests("notes.create")).toEqual([]);
});

test("the palette changes the view of the note pane in front, and its width", async () => {
  useNoteViews.setState({ modes: {}, last: "edit", wide: false });
  useToasts.setState({ items: [] });
  show();
  await act(ready);
  const run = (id: string) => act(() => useCommands.getState().items.get(id)?.run());
  holdNote("a.md", "x");
  act(() => void openTarget(noteTarget("a.md")));
  const labels = [...useCommands.getState().items.values()].filter(({ pane }) => pane).map(({ label }) => label);
  expect(labels).toEqual([
    "하위 페이지 추가",
    "관련 작업 연결",
    "노트: 블록 메뉴",
    "노트: 블록 넣기",
    "노트: 편집으로 보기",
    "노트: 원문으로 보기",
    "노트: 읽기로 보기",
    "노트: 넓게 보기",
  ]);
  run("notes.blockMenu");
  run("notes.insertBlock");
  expect(useToasts.getState().items.map(({ title }) => title)).toEqual([
    expect.stringMatching(/편집기.*다시/),
    expect.stringMatching(/편집기.*다시/),
  ]);
  expect(loadMenu).not.toHaveBeenCalled();
  run("notes.view.source");
  expect(useNoteViews.getState().modes["a.md"]).toBe("source");
  run("notes.blockMenu");
  expect(useToasts.getState().items.at(-1)?.title).toBe("편집 보기에서 열 수 있습니다.");
  run("notes.view.read");
  expect(useNoteViews.getState().modes["a.md"]).toBe("read");
  run("notes.subPage");
  expect(useToasts.getState().items.at(-1)?.title).toBe("편집이나 원문 보기에서 넣을 수 있습니다.");
  run("notes.view.edit");
  act(() => wire.close());
  run("notes.view.read");
  expect(useNoteViews.getState().modes["a.md"]).toBe("edit");
  expect(useToasts.getState().items.at(-1)?.title).toBe("데몬에 연결되면 볼 수 있습니다.");
  run("notes.wide");
  expect(useNoteViews.getState().wide).toBe(true);
});

test("the view commands leave a temporary tab temporary", async () => {
  useNoteViews.setState({ modes: {}, last: "edit", wide: false });
  show();
  await act(ready);
  holdNote("a.md", "x");
  act(() => void openTarget(noteTarget("a.md"), { place: "preview" }));
  const temporary = () => useWorkbench.getState().layout.tabs.map(({ preview }) => preview);
  expect(temporary()).toEqual([true]);
  for (const id of ["notes.view.source", "notes.view.read", "notes.wide"]) {
    act(() => useCommands.getState().items.get(id)?.run());
    expect(temporary(), id).toEqual([true]);
  }
});

test("a new note opens to be written also when notes are read", async () => {
  useNoteViews.setState({ modes: {}, last: "read" });
  show();
  await act(ready);
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  await waitFor(() => expect(noteSelection().path).toBe("새 노트.md"));
  expect(useNoteViews.getState()).toMatchObject({ modes: { "새 노트.md": "edit" }, last: "read" });
});

test("a daily note opens to be written when it was just made, and else like any other note", async () => {
  useNoteViews.setState({ modes: {}, last: "read" });
  show();
  await act(ready);
  const daily = async (path: string, created: boolean) => {
    wire.handlers["notes.daily"] = () => ({ path, created });
    fireEvent.keyDown(window, { code: "KeyD", ctrlKey: true, altKey: true });
    await waitFor(() => expect(noteSelection().path).toBe(path));
  };
  await daily("daily/2026-10-24.md", true);
  await daily("daily/2026-10-25.md", false);
  expect(useNoteViews.getState()).toMatchObject({ modes: { "daily/2026-10-24.md": "edit" }, last: "read" });
  expect(useNoteViews.getState().modes["daily/2026-10-25.md"]).toBeUndefined();
});

test("the palette opens the creation dialog without making a file", async () => {
  show();
  await act(ready);
  const command = useCommands.getState().items.get("notes.newDatabase");
  expect(command?.label).toBe("노트: 새 데이터베이스");
  act(() => command?.run());
  expect(await screen.findByRole("dialog", { name: "새 데이터베이스" })).toBeVisible();
  expect(wire.requests("notes.database_create")).toHaveLength(0);
});
