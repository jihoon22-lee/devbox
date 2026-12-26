import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import * as open from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NotesList } from "./NotesList";
import { noteTarget } from "./notePaths";
import { showNotes } from "./test-pane";
import { NotesWire } from "./test-wire";
import { newNoteFolder, useNoteList } from "./useNoteList";

// Preview dependencies probe canvas on import. These tests exercise DOM controls.
vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});

let wire: NotesWire;
const lists = (favorites: string[], recent: string[] = []) =>
  localStorage.setItem("devbox.notes", JSON.stringify({ version: 1, vaults: { "/v": { favorites, recent } } }));
const stored = () => JSON.parse(localStorage.getItem("devbox.notes") ?? "null")?.vaults["/v"];

beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(260);
  resetWorkbench();
  localStorage.clear();
  useNoteList.setState(useNoteList.getInitialState());
  wire = new NotesWire();
  wire.handlers["system.info"] = () => ({ notesVaultReal: "/v" });
  wire.docs.write({ root: "vault", path: "a/plan.md" }, "alpha body");
  wire.tree = [
    { path: "a", dir: true, title: "" },
    { path: "a/plan.md", dir: false, title: "Plan" },
    { path: "b", dir: true, title: "" },
    { path: "b/deep", dir: true, title: "" },
    { path: "b/deep/x.md", dir: false, title: "Deep" },
  ];
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const press = async (name: string) => userEvent.click(await screen.findByRole("button", { name }));

test("a vanished favourite opens nothing, not even the note of the same title", async () => {
  lists(["gone/plan.md"]);
  wire.tree.push({ path: "gone.md", dir: false, title: "plan" });
  const opened = vi.spyOn(open, "openTarget");
  showNotes(wire);
  const row = await screen.findByRole("button", { name: "plan gone" });
  await waitFor(() => expect(row).toHaveAttribute("aria-disabled", "true"));
  expect(row).toHaveAccessibleDescription("찾을 수 없음");
  await userEvent.dblClick(row);
  expect(opened).not.toHaveBeenCalled();
  await press("목록에서 빼기");
  expect(stored()).toEqual({ favorites: [], recent: [] });
});

test("reveal opens the closed folders, selects the folder and scrolls to its row", async () => {
  // Three rows of room, so that the offset tells which row is put at the top.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(84);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(84);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(260);
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockReturnValue(1000);
  const scrolled = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "scrollTo", { configurable: true, value: scrolled });
  lists([], ["a/plan.md"]);
  useNoteList.setState({ tab: "tags", collapsed: new Set(["b", "b/deep"]), query: "q", closed: new Set(["folders"]) });
  showNotes(wire);
  act(() => useNoteList.getState().reveal("b/deep"));
  // Above `b/deep`: three group heads, one recent note, then `a`, its note and `b`.
  await waitFor(() => expect(scrolled).toHaveBeenCalledWith(expect.objectContaining({ top: 7 * 28 })));
  expect(useNoteList.getState().query).toBe("");
  expect(newNoteFolder()).toBe("b/deep");
  expect(useNoteList.getState().collapsed.size).toBe(0);
  expect(useNoteList.getState().closed.size).toBe(0);
  Reflect.deleteProperty(HTMLElement.prototype, "scrollTo");
});

test("a new note goes to the folder last pressed, until a note or empty space is pressed", async () => {
  wire.handlers["notes.create"] = () => ({ path: "a/새 노트.md" });
  showNotes(wire);
  await press("a");
  expect(screen.getByRole("button", { name: "a" })).toHaveAttribute("aria-current", "true");
  // The first screen has a button of the same name; the one of the list comes first.
  await userEvent.click(screen.getAllByRole("button", { name: "새 노트" })[0]!);
  expect(wire.requests("notes.create")).toEqual([expect.objectContaining({ folder: "a" })]);
  fireEvent.click(screen.getByRole("log", { name: "노트 목록" }));
  expect(newNoteFolder()).toBe("");
  // Twice: a folder row also closes and opens.
  await press("b");
  await press("b");
  await press("Deep");
  expect(newNoteFolder()).toBe("");
});

test("[새 노트] makes the note in the chosen folder and opens the path the daemon answers", async () => {
  wire.handlers["notes.create"] = () => ({ path: "a/새 노트 3.md" });
  const opened = vi.spyOn(open, "openTarget");
  showNotes(wire);
  await press("a");
  await userEvent.click(screen.getAllByRole("button", { name: "새 노트" })[0]!);
  await waitFor(() => expect(opened).toHaveBeenCalledWith(noteTarget("a/새 노트 3.md"), {}));
  expect(wire.requests("notes.create")).toEqual([{ folder: "a", title: "새 노트", template: null }]);
});

test("a failed [만들기] keeps the dialog, what was typed and the reason, and is not sent again", async () => {
  wire.handlers["notes.templates"] = () => ({ items: [{ name: "daily", path: "templates/daily.md" }] });
  wire.handlers["notes.create"] = () => {
    throw new RpcError("notes.busy");
  };
  showNotes(wire);
  await press("새 노트 메뉴");
  await userEvent.click(await screen.findByRole("menuitem", { name: "템플릿으로 만들기…" }));
  const dialog = await screen.findByRole("dialog", { name: "템플릿으로 노트 만들기" });
  await userEvent.type(within(dialog).getByRole("textbox", { name: "제목" }), "회의");
  await within(dialog).findByRole("radio", { name: "daily" });
  await userEvent.click(within(dialog).getByRole("button", { name: "만들기" }));
  expect(await within(dialog).findByRole("alert")).toHaveTextContent("노트 링크를 고치는 중입니다.");
  expect(within(dialog).getByRole("textbox", { name: "제목" })).toHaveValue("회의");
  expect(wire.requests("notes.create")).toHaveLength(1);
});

test("closing the list lets the chosen folder go", async () => {
  const view = showNotes(wire);
  await press("a");
  view.unmount();
  await waitFor(() => expect(useNoteList.getState().folder).toBeUndefined());
});

test("an opened note goes to the recent ones, and one that is not there does not", async () => {
  showNotes(wire);
  await press("Plan");
  await waitFor(() => expect(stored()?.recent).toEqual(["a/plan.md"]));
  // The daemon leases a note with no file as an empty one.
  await press("Deep");
  await screen.findByText("노트를 찾을 수 없습니다");
  expect(stored().recent).toEqual(["a/plan.md"]);
});

test("the second press of a double click stays with the note pressed first, though the rows moved", async () => {
  showNotes(wire);
  const row = await screen.findByRole("button", { name: "Plan" });
  fireEvent.click(row, { detail: 1 });
  const other = await screen.findByRole("button", { name: "b" });
  // The list reordered and another row is under the pointer.
  fireEvent.click(other, { detail: 2 });
  fireEvent.doubleClick(other);
  expect(other).toHaveAttribute("aria-expanded", "true");
  await waitFor(() => expect(useDocuments.getState().docs).not.toEqual({}));
  expect(Object.values(useDocuments.getState().docs).map((doc) => keyId(doc.key))).toEqual([
    keyId({ root: "vault", path: "a/plan.md" }),
  ]);
});

test("the star of the note head and the row menu keep and drop a favourite", async () => {
  showNotes(wire);
  await press("Plan");
  const star = () => screen.getAllByRole("button", { name: "즐겨찾기" }).find((b) => b.hasAttribute("aria-pressed"))!;
  await waitFor(() => expect(star()).toBeEnabled());
  await userEvent.click(star());
  expect(stored().favorites).toEqual(["a/plan.md"]);
  expect(star()).toHaveAttribute("aria-pressed", "true");
  await press("즐겨찾기 Plan 메뉴");
  await userEvent.click(await screen.findByRole("menuitem", { name: "즐겨찾기에서 빼기" }));
  expect(stored().favorites).toEqual([]);
});

const list = () => within(screen.getByRole("tabpanel"));
const finding = () => screen.findByRole("searchbox", { name: "노트 찾기" });
const type = (box: HTMLElement, value: string) => fireEvent.change(box, { target: { value } });
const hit = (path: string, title: string) => ({ path, title, snippet: `${title} 둘째 줄`, rangesUtf16: [] });
const hits = (items: ReturnType<typeof hit>[], truncated = false) => ({ rev: "1", items, truncated });

test("the find box asks once the typing rests, not for every step of a composition", async () => {
  wire.handlers["search.notes"] = () => hits([hit("a/plan.md", "Plan")]);
  showNotes(wire);
  const box = await finding();
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  fireEvent.compositionStart(box);
  for (const text of ["ㄱ", "가", "간"]) {
    type(box, text);
    await act(() => vi.advanceTimersByTimeAsync(150));
  }
  expect(wire.requests("search.notes")).toHaveLength(0);
  await act(() => vi.advanceTimersByTimeAsync(100));
  expect(wire.requests("search.notes")).toEqual([{ text: "간", limit: 50 }]);
  // The answer is handed to the screen by a timer too.
  await act(() => vi.advanceTimersByTimeAsync(10));
  vi.useRealTimers();
  expect(await screen.findByRole("button", { name: "Plan a" })).toHaveAccessibleDescription("Plan 둘째 줄");
});

test("a late answer to earlier text does not cover the newer one, and earlier rows stay while asking", async () => {
  const answer: Record<string, (value: unknown) => void> = {};
  wire.handlers["search.notes"] = ({ text }) => new Promise((done) => (answer[text as string] = done));
  showNotes(wire);
  const box = await finding();
  type(box, "a");
  await waitFor(() => expect(answer.a).toBeDefined());
  type(box, "ab");
  await waitFor(() => expect(answer.ab).toBeDefined());
  await act(async () => answer.ab?.(hits([hit("new.md", "New")], true)));
  await screen.findByRole("button", { name: "New 보관함" });
  expect(screen.getByText("앞의 50개만 보입니다. 낱말을 더 넣어 주세요.")).toBeVisible();
  await act(async () => answer.a?.(hits([hit("old.md", "Old")])));
  expect(screen.queryByRole("button", { name: "Old 보관함" })).toBeNull();
  type(box, "abc");
  await waitFor(() => expect(answer.abc).toBeDefined());
  expect(screen.getByRole("button", { name: "New 보관함" })).toBeVisible();
  await act(async () => answer.abc?.(hits([])));
  expect(await screen.findByText("‘abc’이 들어 있는 노트가 없습니다.")).toBeVisible();
  // The empty answer says nothing about longer text.
  type(box, "abcd");
  expect(screen.queryByText(/들어 있는 노트가 없습니다/)).toBeNull();
});

test("nothing found over a vault that is not all read says so", async () => {
  wire.handlers["search.notes"] = () => hits([]);
  wire.handlers["notes.tree"] = () => ({ rev: "1", items: [], truncated: false, nextCursor: null, incomplete: true });
  showNotes(wire);
  type(await finding(), "zz");
  await screen.findByText("‘zz’이 들어 있는 노트가 없습니다.");
  expect(await screen.findByText("노트를 읽는 중이거나 읽지 못한 폴더가 있습니다.")).toBeVisible();
});

test("search.changed reads the results again", async () => {
  wire.handlers["search.notes"] = () => hits([hit("a/plan.md", "Plan")]);
  showNotes(wire);
  type(await finding(), "pl");
  await screen.findByRole("button", { name: "Plan a" });
  act(() => wire.emit("search.changed", { rev: "2" }, "2"));
  await waitFor(() => expect(wire.requests("search.notes")).toHaveLength(2));
});

test("the same text searched again after the box was empty reads the notes again", async () => {
  wire.handlers["search.notes"] = () => hits([hit("a/plan.md", "Plan")]);
  showNotes(wire);
  const box = await finding();
  type(box, "pl");
  await screen.findByRole("button", { name: "Plan a" });
  type(box, "");
  // Nothing on screen hears of this change.
  wire.handlers["search.notes"] = () => hits([hit("b.md", "B")]);
  act(() => wire.emit("search.changed", { rev: "2" }, "2"));
  type(box, "pl");
  expect(await screen.findByRole("button", { name: "B 보관함" })).toBeVisible();
  expect(screen.queryByRole("button", { name: "Plan a" })).toBeNull();
});

test("a list closed and opened again reads its search again", async () => {
  wire.handlers["search.notes"] = () => hits([hit("a/plan.md", "Plan")]);
  const shell = (open: boolean) => (
    <TooltipProvider>
      <RpcProvider client={wire.client}>{open && <NotesList />}</RpcProvider>
    </TooltipProvider>
  );
  const view = render(shell(true));
  type(await finding(), "pl");
  await screen.findByRole("button", { name: "Plan a" });
  view.rerender(shell(false));
  wire.handlers["search.notes"] = () => hits([hit("b.md", "B")]);
  view.rerender(shell(true));
  expect(await screen.findByRole("button", { name: "B 보관함" })).toBeVisible();
});

test("a failed search says so and asks again on [다시 시도]", async () => {
  wire.handlers["search.notes"] = () => {
    throw new RpcError("internal");
  };
  showNotes(wire);
  type(await finding(), "pl");
  await list().findByRole("alert");
  wire.handlers["search.notes"] = () => hits([hit("a/plan.md", "Plan")]);
  await userEvent.click(list().getByRole("button", { name: "다시 시도" }));
  expect(await screen.findByRole("button", { name: "Plan a" })).toBeVisible();
  expect(list().queryByRole("alert")).toBeNull();
});

test("note search turned off offers no retry that cannot succeed", async () => {
  wire.handlers["search.notes"] = () => {
    throw new RpcError("search.notes_disabled");
  };
  showNotes(wire);
  type(await finding(), "pl");
  expect(await list().findByRole("alert")).toHaveTextContent("노트 검색을 껐습니다.");
  expect(list().queryByRole("button", { name: "다시 시도" })).toBeNull();
});

test("Down goes to the first result and Escape clears, neither while composing", async () => {
  wire.handlers["search.notes"] = () => hits([hit("a/plan.md", "Plan"), hit("b.md", "B")]);
  showNotes(wire);
  const box = await finding();
  type(box, "pl");
  const first = await screen.findByRole("button", { name: "Plan a" });
  box.focus();
  for (const composing of [{ isComposing: true }, { keyCode: 229 }]) {
    fireEvent.keyDown(box, { key: "Escape", ...composing });
    fireEvent.keyDown(box, { key: "Enter", ...composing });
    expect(box).toHaveValue("pl");
  }
  fireEvent.keyDown(box, { key: "ArrowDown" });
  expect(first).toHaveFocus();
  fireEvent.keyDown(box, { key: "Escape" });
  expect(box).toHaveValue("");
  expect(screen.queryByRole("button", { name: "Plan a" })).toBeNull();
  expect(screen.getByRole("log", { name: "노트 목록" })).toBeInTheDocument();
  // New text after clearing does not bring the old rows back.
  wire.handlers["search.notes"] = () => new Promise(() => {});
  type(box, "z");
  await waitFor(() => expect(wire.requests("search.notes")).toHaveLength(2));
  expect(screen.queryByRole("button", { name: "Plan a" })).toBeNull();
  // Spaces alone are no search.
  type(box, "  ");
  expect(screen.getByRole("log", { name: "노트 목록" })).toBeInTheDocument();
});

test("note search marks the title and snippet and selects the body hit", async () => {
  wire.docs.write({ root: "vault", path: "a/plan.md" }, "alpha Plan");
  wire.handlers["search.notes"] = () => ({
    rev: "1",
    truncated: false,
    items: [
      {
        ...hit("a/plan.md", "Plan"),
        snippet: "alpha Plan",
        titleRangesUtf16: [[0, 2]],
        rangesUtf16: [[6, 8]],
        found: { atUtf16: 6, text: "Pl" },
      },
    ],
  });
  showNotes(wire);
  type(await finding(), "pl");
  const row = await screen.findByRole("button", { name: "Plan a" });
  expect([...row.querySelectorAll("mark")].map((mark) => mark.textContent)).toEqual(["Pl", "Pl"]);
  await userEvent.click(row);
  await waitFor(() => expect(document.getSelection()?.toString()).toBe("Pl"));
});

test("a result row opens a preview tab as the other lists do", async () => {
  wire.handlers["search.notes"] = () => hits([hit("a/plan.md", "Plan")]);
  const opened = vi.spyOn(open, "openTarget");
  showNotes(wire);
  type(await finding(), "pl");
  await press("Plan a");
  expect(opened).toHaveBeenCalledWith(noteTarget("a/plan.md"), { place: "preview", show: "visible" });
});

test("a tag lists its notes, the next page follows, and [태그 목록] goes back", async () => {
  const note = (n: number) => ({ path: `t/${n}.md`, title: `N${n}` });
  wire.handlers["notes.tags"] = () => ({ rev: "1", items: [{ tag: "업무", count: 3 }], truncated: false });
  wire.handlers["notes.with_tag"] = ({ cursor }) =>
    cursor
      ? { rev: "1", items: [note(2)], nextCursor: null }
      : { rev: "1", items: [note(0), note(1)], nextCursor: "t/1.md" };
  const opened = vi.spyOn(open, "openTarget");
  useNoteList.setState({ tab: "tags" });
  showNotes(wire);
  await press("#업무 3");
  expect(await screen.findByRole("heading", { name: "#업무" })).toBeVisible();
  fireEvent.click(await screen.findByRole("button", { name: "N0 t" }));
  expect(opened).toHaveBeenCalledWith(noteTarget("t/0.md"), { place: "preview", show: "visible" });
  await press("더 보기");
  await screen.findByRole("button", { name: "N2 t" });
  expect(wire.requests("notes.with_tag")).toEqual([
    { tag: "업무", cursor: null },
    { tag: "업무", cursor: "t/1.md" },
  ]);
  expect(screen.queryByRole("button", { name: "더 보기" })).toBeNull();
  act(() => wire.emit("notes.changed", { rev: "2", paths: [], databases: false }, "2"));
  await waitFor(() => expect(wire.requests("notes.with_tag").length).toBeGreaterThan(2));
  await press("태그 목록");
  expect(await screen.findByRole("list", { name: "태그" })).toBeVisible();
});

test("a failed next page keeps the rows and offers [다시 시도]", async () => {
  let fails = true;
  wire.handlers["notes.with_tag"] = ({ cursor }) => {
    if (cursor && fails) throw new RpcError("notes.busy");
    const path = cursor ? "b.md" : "a.md";
    return { rev: "1", items: [{ path, title: path }], nextCursor: cursor ? null : "a.md" };
  };
  useNoteList.setState({ tab: "tags", tag: "업무" });
  showNotes(wire);
  await press("더 보기");
  expect(await list().findByRole("alert")).toHaveTextContent("노트 링크를 고치는 중입니다.");
  expect(screen.getByRole("button", { name: "a.md 보관함" })).toBeVisible();
  fails = false;
  await userEvent.click(list().getByRole("button", { name: "다시 시도" }));
  expect(await screen.findByRole("button", { name: "b.md 보관함" })).toBeVisible();
  expect(list().queryByRole("alert")).toBeNull();
});

test("a tag nothing carries says so", async () => {
  wire.handlers["notes.with_tag"] = () => ({ rev: "1", items: [], nextCursor: null });
  wire.handlers["notes.tree"] = () => ({ rev: "1", items: [], truncated: false, nextCursor: null, incomplete: true });
  useNoteList.setState({ tab: "tags", tag: "없음" });
  showNotes(wire);
  expect(await screen.findByText("이 태그가 붙은 노트가 없습니다.")).toBeVisible();
  expect(await screen.findByText("노트를 읽는 중이거나 읽지 못한 폴더가 있습니다.")).toBeVisible();
});
