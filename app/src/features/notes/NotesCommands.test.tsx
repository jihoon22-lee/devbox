import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useCommands } from "../../shell/commands";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { NotesCommands } from "./NotesCommands";
import { noteTarget } from "./notePaths";
import { useSubPageAsk } from "./subPage";
import { noteSelection } from "./test-selection";
import { holdNote, NotesWire } from "./test-wire";
import { listShown, useNoteList } from "./useNoteList";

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
  await ready();
  fireEvent.keyDown(window, { code: "KeyD", ctrlKey: true, altKey: true });
  await waitFor(() => expect(noteSelection().path).toBe("daily/2026-10-24.md"));
  expect(wire.requests("notes.daily")).toEqual([{ date: null }]);
  expect(navigate).toHaveBeenCalledTimes(1);
});

test("a popout window leaves the daily and new-note shortcuts to the main window", async () => {
  window.name = "popout-note-61";
  window.history.replaceState(null, "", "/popout/note/a.md");
  const navigate = show();
  await ready();
  fireEvent.keyDown(window, { code: "KeyD", ctrlKey: true, altKey: true });
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  await new Promise((done) => setTimeout(done, 20));
  expect(wire.requests("notes.daily")).toEqual([]);
  expect(wire.requests("notes.create")).toEqual([]);
  expect(navigate).not.toHaveBeenCalled();
});

test("Ctrl+N makes a new note only in the notes section", async () => {
  show();
  await ready();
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
  await ready();
  fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true });
  await waitFor(() =>
    expect(wire.requests("notes.create")).toEqual([{ folder: "운영", title: "새 노트", template: null }]),
  );
  hide();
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
  await ready();
  await waitFor(() => expect(wire.requests("system.info")).toHaveLength(1));
  wire.emit("documents.moved", { from: { root: "vault", path: "a.md" }, to: { root: "vault", path: "b.md" } });
  expect(favorites()).toEqual(["a.md", "c.md"]);
  answer({ notesVaultReal: "/v" });
  await waitFor(() => expect(favorites()).toEqual(["b.md", "c.md"]));
  wire.emit("documents.moved", { from: { root: "vault", path: "c.md" }, to: { root: "vault", path: "d.md" } });
  expect(favorites()).toEqual(["b.md", "d.md"]);
  localStorage.clear();
});

test("the palette asks the note pane in front for a sub-page", async () => {
  show();
  const command = () => useCommands.getState().items.get("notes.subPage");
  expect(command()).toBeUndefined();
  holdNote("a.md", "x");
  act(() => void openTarget(noteTarget("a.md")));
  expect(command()).toMatchObject({ label: "하위 페이지 추가", pane: true });
  act(() => command()?.run());
  expect(useSubPageAsk.getState().path).toBe("a.md");
  useSubPageAsk.setState({ path: undefined });
});
