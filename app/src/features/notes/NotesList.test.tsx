import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import * as open from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { showNotes } from "./test-pane";
import { NotesWire } from "./test-wire";
import { newNoteFolder, useNoteList } from "./useNoteList";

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
  const scrolled = vi.fn();
  Object.defineProperty(HTMLElement.prototype, "scrollTo", { configurable: true, value: scrolled });
  lists([], ["a/plan.md"]);
  useNoteList.setState({ tab: "tags", collapsed: new Set(["b", "b/deep"]), query: "q", closed: new Set(["folders"]) });
  showNotes(wire);
  act(() => useNoteList.getState().reveal("b/deep"));
  const folder = await screen.findByRole("button", { name: "deep" });
  expect(folder).toHaveAttribute("aria-current", "true");
  expect(screen.getByRole("button", { name: "Deep" })).toBeVisible();
  expect(useNoteList.getState().query).toBe("");
  await waitFor(() => expect(scrolled).toHaveBeenCalled());
  expect(newNoteFolder()).toBe("b/deep");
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
