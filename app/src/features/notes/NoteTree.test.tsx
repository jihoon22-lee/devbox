import { act, cleanup, createEvent, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { NoteTree } from "./NoteTree";
import { noteMemory } from "./noteMemory";
import { noteKey } from "./notePaths";
import { NotesWire } from "./test-wire";
import { useNoteList } from "./useNoteList";

// Preview dependencies probe canvas on import. These tests exercise DOM controls.
vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});

beforeEach(() => {
  // jsdom has no layout: give the virtual list a viewport.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(260);
  localStorage.clear();
  useNoteList.setState(useNoteList.getInitialState());
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const templateAsked = vi.fn();
const databaseAsked = vi.fn();

function show(wire: NotesWire) {
  return render(
    <RpcProvider client={wire.client}>
      <NoteTree onDatabase={databaseAsked} onTemplate={templateAsked} />
    </RpcProvider>,
  );
}

test("a vault the daemon turned off says how to turn it back on, with no retry that cannot succeed", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.tree"] = () => {
    throw new RpcError("notes.disabled");
  };
  show(wire);
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("노트 설정을 읽지 못해 노트를 껐습니다.");
  expect(alert).toHaveTextContent("설정 → 앱 진단 → [다시 설정]을 눌러 주세요.");
  // The daemon answers every notes call with this error until it restarts: retrying only repeats it.
  expect(screen.queryByRole("button", { name: "다시 시도" })).toBeNull();
  expect(wire.requests("notes.tree")).toHaveLength(1);
});

test("any other failure to read the tree shows the message of its code and still offers a retry", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.tree"] = () => {
    throw new RpcError("notes.busy");
  };
  show(wire);
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("노트 링크를 고치는 중입니다.");
  expect(alert).toHaveTextContent("잠시 뒤 다시 시도해 주세요.");
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("notes.tree")).toHaveLength(2));
});

async function dragged() {
  const wire = new NotesWire();
  wire.tree = [
    { path: "dir", dir: true, title: "" },
    { path: "dir/note.md", dir: false, title: "Note" },
    { path: "other", dir: true, title: "" },
    { path: "other/x.md", dir: false, title: "X" },
  ];
  wire.handlers["system.info"] = () => ({ notesVaultReal: "/v" });
  wire.handlers["notes.rename"] = () => ({ opId: "1" });
  wire.handlers["notes.rename_status"] = () => ({ state: "done", failed: [], truncated: false, reason: null });
  localStorage.setItem(
    "devbox.notes",
    JSON.stringify({ version: 1, vaults: { "/v": { favorites: ["other/x.md"], recent: ["dir/note.md"] } } }),
  );
  show(wire);
  await screen.findByRole("button", { name: "즐겨찾기" });
  return wire;
}

const transfer = () => ({
  types: ["application/x-devbox-note"],
  getData: () => "dir/note.md",
  setData: () => {},
});

function dragOnto(target: Element) {
  const dataTransfer = transfer();
  const over = createEvent.dragOver(target, { dataTransfer });
  fireEvent(target, over);
  return { over, drop: () => fireEvent.drop(target, { dataTransfer }) };
}

const marks = () => document.querySelectorAll("[data-drop]").length;

test.each([
  ["a folder", () => screen.getByRole("button", { name: "other" }), "other/note.md"],
  ["empty space", () => screen.getByRole("log", { name: "노트 목록" }), "note.md"],
])("a note dropped onto %s moves there", async (_name, target, newPath) => {
  const wire = await dragged();
  const gesture = dragOnto(target());
  expect(gesture.over.defaultPrevented).toBe(true);
  expect(marks()).toBe(1);
  gesture.drop();
  await waitFor(() => expect(wire.requests("notes.rename")).toEqual([expect.objectContaining({ newPath })]));
});

test.each([
  ["the favourites head", () => screen.getByRole("button", { name: "즐겨찾기" })],
  ["a favourite", () => screen.getByRole("button", { name: "X other" })],
  ["a recent note", () => screen.getByRole("button", { name: "Note dir" })],
])("a note dropped onto %s stays where it is, with no mark", async (_name, target) => {
  const wire = await dragged();
  // The mark of a drop on empty space, passed on the way, goes too.
  dragOnto(screen.getByRole("log", { name: "노트 목록" }));
  const gesture = dragOnto(target());
  expect(gesture.over.defaultPrevented).toBe(false);
  expect(marks()).toBe(0);
  gesture.drop();
  await new Promise((done) => setTimeout(done, 20));
  expect(wire.requests("notes.rename")).toEqual([]);
});

test("an incomplete reading says so, and the empty change that ends it reads the tree again", async () => {
  const wire = new NotesWire();
  let incomplete = true;
  wire.handlers["notes.tree"] = () => ({
    rev: incomplete ? "1" : "2",
    items: [],
    nextCursor: null,
    truncated: false,
    incomplete,
  });
  show(wire);
  await screen.findByText("노트를 읽는 중이거나 읽지 못한 폴더가 있습니다.");
  incomplete = false;
  wire.emit("notes.changed", { rev: "2", paths: [], databases: false });
  await screen.findByText("노트가 없습니다");
  expect(screen.queryByText("노트를 읽는 중이거나 읽지 못한 폴더가 있습니다.")).toBeNull();
});

/** A stored favourite that the tree does not list. */
function favouriteOf(path: string, tree: () => unknown) {
  const wire = new NotesWire();
  wire.handlers["system.info"] = () => ({ notesVaultReal: "/v" });
  wire.handlers["notes.tree"] = tree;
  localStorage.setItem(
    "devbox.notes",
    JSON.stringify({ version: 1, vaults: { "/v": { favorites: [path], recent: [] } } }),
  );
  show(wire);
  return wire;
}
const page = (rev: string, paths: string[], more: object = {}) => ({
  rev,
  items: paths.map((path) => ({ path, dir: false, title: "" })),
  nextCursor: null,
  truncated: false,
  incomplete: false,
  ...more,
});
const never = () => new Promise(() => {});
const settle = () => act(() => new Promise<void>((done) => setTimeout(done, 20)));

test.each([
  ["was cut", () => page("1", ["a.md"], { truncated: true })],
  ["is incomplete", () => page("1", ["a.md"], { incomplete: true })],
  ["is still being read", never],
])("a favourite is not called lost while the tree %s", async (_name, tree) => {
  const wire = favouriteOf("far.md", tree);
  const row = await screen.findByRole("button", { name: "far 보관함" });
  await waitFor(() => expect(wire.requests("notes.tree")).toHaveLength(1));
  await settle();
  expect(row).not.toHaveAttribute("aria-disabled");
  expect(screen.queryByRole("button", { name: "목록에서 빼기" })).toBeNull();
});

test("a lost favourite stays lost while the tree is read again, until a whole tree shows it", async () => {
  let answer = () => page("1", ["a.md"]) as unknown;
  let finish = (_page: unknown) => {};
  const wire = favouriteOf("far.md", () => answer());
  const row = await screen.findByRole("button", { name: "far 보관함" });
  await waitFor(() => expect(row).toHaveAttribute("aria-disabled", "true"));
  const forget = screen.getByRole("button", { name: "목록에서 빼기" });
  forget.focus();
  answer = () =>
    new Promise((done) => {
      finish = done;
    });
  wire.emit("notes.changed", { rev: "2", paths: ["a.md"], databases: false });
  await waitFor(() => expect(wire.requests("notes.tree")).toHaveLength(2));
  await settle();
  expect(row).toHaveAttribute("aria-disabled", "true");
  expect(forget).toHaveFocus();
  act(() => finish(page("2", ["a.md", "far.md"])));
  await waitFor(() => expect(row).not.toHaveAttribute("aria-disabled"));
});

test("a favourite that was just renamed is not called lost by the tree read before", async () => {
  favouriteOf("old.md", () => page("1", ["old.md"]));
  await screen.findByRole("button", { name: "old 보관함" });
  await settle();
  // The daemon says the note moved before the changed tree arrives.
  act(() => noteMemory.moved("/v", noteKey("old.md"), noteKey("new.md")));
  const row = screen.getByRole("button", { name: "new 보관함" });
  expect(row).not.toHaveAttribute("aria-disabled");
  expect(screen.queryByRole("button", { name: "목록에서 빼기" })).toBeNull();
});

test.each([
  ["was cut", { truncated: true }],
  ["is incomplete", { incomplete: true }],
])("a lost favourite is found again by a tree that lists it, though that tree %s", async (_name, part) => {
  let tree = page("1", ["a.md"]);
  const wire = favouriteOf("far.md", () => tree);
  const row = await screen.findByRole("button", { name: "far 보관함" });
  await waitFor(() => expect(row).toHaveAttribute("aria-disabled", "true"));
  tree = page("2", ["b.md"], part);
  wire.emit("notes.changed", { rev: "2", paths: [], databases: false });
  await screen.findByRole("button", { name: "b" });
  expect(row).toHaveAttribute("aria-disabled", "true");
  tree = page("3", ["far.md"], part);
  wire.emit("notes.changed", { rev: "3", paths: [], databases: false }, "3");
  await waitFor(() => expect(row).not.toHaveAttribute("aria-disabled"));
});

test("the menu of a folder makes a note there, plain or from a template", async () => {
  const wire = new NotesWire();
  wire.tree = [{ path: "운영/a.md", dir: false, title: "A" }];
  wire.handlers["notes.create"] = () => ({ path: "운영/새 노트.md" });
  show(wire);
  const menu = async (name: string) => {
    await userEvent.click(await screen.findByRole("button", { name: "운영 메뉴" }));
    await userEvent.click(await screen.findByRole("menuitem", { name }));
  };
  await menu("여기에 새 노트");
  await waitFor(() =>
    expect(wire.requests("notes.create")).toEqual([{ folder: "운영", title: "새 노트", template: null }]),
  );
  await menu("새 데이터베이스…");
  await waitFor(() => expect(databaseAsked).toHaveBeenCalledWith("운영"));
  await menu("여기에 템플릿으로 만들기…");
  await waitFor(() => expect(templateAsked).toHaveBeenCalledWith("운영"));
  expect(wire.requests("notes.create")).toHaveLength(1);
});
