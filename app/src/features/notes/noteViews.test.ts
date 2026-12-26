import { beforeEach, expect, test, vi } from "vitest";
import type { Doc } from "../documents/machine";
import { useDocuments } from "../documents/store";
import { noteKey } from "./notePaths";
import { moveNoteViews, useNoteViews } from "./noteViews";

const KEY = "devbox.notes.view";
const views = () => useNoteViews.getState();
const saved = () => JSON.parse(localStorage.getItem(KEY) ?? "null");
/** The open documents, by ID. */
const open = (docs: Record<string, string>) =>
  useDocuments.setState({
    docs: Object.fromEntries(
      Object.entries(docs).map(([id, path]) => [id, { id, key: noteKey(path), text: "", state: "Clean" } as Doc]),
    ),
  });
/** What a window that starts now would begin with. */
async function started() {
  vi.resetModules();
  const { useNoteViews } = await import("./noteViews");
  const { last, wide } = useNoteViews.getState();
  return { last, wide };
}

beforeEach(() => {
  localStorage.clear();
  open({});
  useNoteViews.setState({ modes: {}, failed: {}, last: "edit", wide: false });
});

test("a note opens in the view chosen last, and keeps it when another note is seen in another view", () => {
  views().settle("a.md");
  expect(views().modes).toEqual({ "a.md": "edit" });
  views().choose("a.md", "read");
  views().settle("b.md");
  views().choose("a.md", "source");
  views().settle("b.md");
  views().settle("c.md");
  expect(views()).toMatchObject({ last: "source", modes: { "a.md": "source", "b.md": "read", "c.md": "source" } });
});

test("a note just made is there to be written", () => {
  views().choose("a.md", "read");
  views().settle("new.md", true);
  // The screen of the note, a moment later.
  views().settle("new.md");
  expect(views()).toMatchObject({ last: "read", modes: { "new.md": "edit" } });
  views().choose("a.md", "source");
  views().settle("newer.md", true);
  expect(views().modes["newer.md"]).toBe("source");
});

test("the next window starts with the last view and the width", async () => {
  expect(await started()).toEqual({ last: "edit", wide: false });
  views().choose("a.md", "read");
  views().setWide(true);
  expect(saved()).toEqual({ version: 1, mode: "read", wide: true });
  expect(await started()).toEqual({ last: "read", wide: true });
});

test("each choice writes its own value and leaves what another window wrote of the other one", () => {
  localStorage.setItem(KEY, JSON.stringify({ version: 1, mode: "source", wide: true }));
  views().choose("a.md", "read");
  expect(saved()).toEqual({ version: 1, mode: "read", wide: true });
  localStorage.setItem(KEY, JSON.stringify({ version: 1, mode: "source", wide: true }));
  views().setWide(false);
  expect(saved()).toEqual({ version: 1, mode: "source", wide: false });
});

test.each(["{", "null", "[]", "3", '{"version":1}', '{"version":1,"mode":"draft","wide":"yes"}'])(
  "a broken value is as none: %s",
  async (value) => {
    localStorage.setItem(KEY, value);
    expect(await started()).toEqual({ last: "edit", wide: false });
    views().choose("a.md", "read");
    expect(saved()).toEqual({ version: 1, mode: "read", wide: false });
  },
);

test("what a newer version wrote is neither read nor written over", async () => {
  const newer = '{"version":2,"mode":"read","wide":true}';
  localStorage.setItem(KEY, newer);
  expect(await started()).toEqual({ last: "edit", wide: false });
  views().choose("a.md", "source");
  views().setWide(true);
  expect(localStorage.getItem(KEY)).toBe(newer);
  expect(views()).toMatchObject({ last: "source", wide: true });
});

test("the view follows a rename: an open note with its document, the others when the daemon tells", () => {
  open({ 1: "일/a.md" });
  views().choose("일/a.md", "read");
  views().choose("일/b.md", "source");
  views().choose("c.md", "read");
  // The folder is renamed. The open note goes over only when its document does.
  moveNoteViews(noteKey("일"), noteKey("업무"));
  expect(views().modes).toEqual({ "일/a.md": "read", "업무/b.md": "source", "c.md": "read" });
  open({ 1: "업무/a.md" });
  expect(views().modes).toEqual({ "업무/a.md": "read", "업무/b.md": "source", "c.md": "read" });
  // Told after the document went over.
  moveNoteViews(noteKey("일"), noteKey("업무"));
  expect(views().modes).toEqual({ "업무/a.md": "read", "업무/b.md": "source", "c.md": "read" });
});

test("two notes that change names change views too", () => {
  open({ 1: "a.md", 2: "b.md" });
  views().choose("a.md", "read");
  views().choose("b.md", "source");
  open({ 1: "b.md", 2: "a.md" });
  expect(views().modes).toEqual({ "a.md": "source", "b.md": "read" });
});

test("a failed edit view is forgotten with the session of its document", () => {
  open({ 1: "a.md", 2: "b.md" });
  views().fail("1");
  views().fail("2");
  open({ 1: "c.md", 2: "b.md" });
  expect(views().failed).toEqual({ 1: true, 2: true });
  open({ 2: "b.md" });
  expect(views().failed).toEqual({ 2: true });
});
