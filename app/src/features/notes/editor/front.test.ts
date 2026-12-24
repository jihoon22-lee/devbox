import { EditorState, Text } from "@codemirror/state";
import { afterEach, expect, test, vi } from "vitest";
import { fromStore } from "../../documents/editorExtensions";
import { frontEnd } from "../markdown/front";
import { front } from "./front";
import { entered, placed, start, touches } from "./touch";

afterEach(() => vi.restoreAllMocks());

const doc = (text: string) => Text.of(text.split("\n"));

/** The same numbers for each run. */
function random(seed: number) {
  let state = seed;
  return (below: number) => {
    state = (state * 1103515245 + 12345) % 2147483648;
    return Math.floor((state / 2147483648) * below);
  };
}

test("after 2,000 random changes the field is what a new count gives", () => {
  const next = random(20261224);
  const pieces = ["---", "\n---\n", "\n", "-", "글", "a: 1\n", "---\na: 1\n---\n", " ", "---글", "\n\n"];
  let state = EditorState.create({ doc: "---\na: 1\n---\n본문\n---\n끝", extensions: front });
  const seen = new Set<number>();
  for (let i = 0; i < 2000; i++) {
    const { length } = state.doc;
    // Near the start more often: that is where the front matter is.
    const from = next(next(3) ? Math.min(length, 20) + 1 : length + 1);
    const to = Math.min(length, from + (next(2) ? next(length > 200 ? 60 : 8) : 0));
    const changes = [{ from, to, insert: next(4) ? (pieces[next(pieces.length)] ?? "") : "" }];
    if (!next(5)) changes.push({ from: length, to: length, insert: pieces[next(pieces.length)] ?? "" });
    state = state.update({ changes }).state;
    const value = state.field(front);
    seen.add(value);
    if (value !== frontEnd(state.doc)) expect({ i, value, text: state.doc.toString() }).toBe(frontEnd(state.doc));
  }
  // The changes did open and close front matter.
  expect(seen.size).toBeGreaterThan(10);
});

test("a letter in a note of 2 MiB whose front matter is never closed counts nothing again", () => {
  let state = EditorState.create({ doc: `---\n${"가나다 라마바\n".repeat(270_000)}`, extensions: front });
  expect(state.doc.length).toBeGreaterThan(2 * 1024 * 1024);
  const lines = vi.spyOn(Text.prototype, "iterLines");
  state = state.update({ changes: { from: 1_000_000, insert: "글" } }).state;
  state = state.update({ changes: { from: state.doc.length, insert: "\n글" } }).state;
  expect(state.field(front)).toBe(0);
  expect(lines).not.toHaveBeenCalled();
  const line = state.doc.lineAt(1_000_000);
  state = state.update({ changes: { from: line.from, to: line.to, insert: "---" } }).state;
  expect(state.field(front)).toBe(line.from + 4);
});

test.each([
  ["an empty note", "", 0],
  ["blank lines only", "\n\n\n", 0],
  ["front matter without a last line break", "---\na: 1\n---", 12],
  ["the line behind front matter", "---\na: 1\n---\n# 제목", 15],
  ["front matter and blank lines", "---\na: 1\n---\n\n글", 13],
  ["plain text", "글", 0],
  ["a heading", "## 제목", 3],
  ["an empty heading", "#", 1],
  ["a bold word", "**굵은** 글", 0],
  ["an item", "- 글", 2],
  ["an item with a wide gap", "-   글", 4],
  ["an indented item", "  - 글", 4],
  ["a number", "10. 글", 4],
  ["a task", "- [ ] 일", 6],
  ["a list in a list", "- - 글", 4],
  ["a rule that looks like a list", "- - -", 0],
  ["a task in a quote", "> - [x] 일", 8],
  ["a heading in a quote", "> ## 제목", 5],
  ["an item that begins with code", "-      코드", 2],
  ["indented code", "    - 글", 0],
  ["a fence", "```\n글\n```", 0],
])("the cursor of a note just opened: %s", (_, text, at) => {
  expect(start(doc(text))).toBe(at);
});

test("only the first line of the text is parsed for the first cursor", () => {
  expect(start(doc(`# ${"가".repeat(3000)}\n${"글\n".repeat(200_000)}`))).toBe(2);
});

test("the cursor counts as placed once the user moved it or wrote", () => {
  const made = (head: number) =>
    EditorState.create({ doc: "# 제목\n글", selection: { anchor: head }, extensions: placed });
  const fresh = made(2);
  expect(fresh.field(placed)).toBe(false);
  expect(made(0).field(placed)).toBe(true);
  expect(fresh.update({ selection: { anchor: 2 } }).state.field(placed)).toBe(true);
  expect(fresh.update({ changes: { from: 5, insert: "a" } }).state.field(placed)).toBe(true);
  const outside = fresh.update({ changes: { from: 0, insert: "앞\n" }, annotations: fromStore.of(true) }).state;
  expect(outside.field(placed)).toBe(false);
});

test("marks show when a selection touches them; a block opens when an end of the selection is inside", () => {
  const at = (
    anchor: number,
    head = anchor,
    extensions: readonly (typeof placed | ReturnType<typeof EditorState.readOnly.of>)[] = [placed],
  ) => EditorState.create({ doc: "가나다라마바사", selection: { anchor, head }, extensions: [...extensions] });
  for (const [anchor, head, touched, open] of [
    [2, 2, true, true],
    [5, 5, true, true],
    [1, 1, false, false],
    [6, 6, false, false],
    [1, 6, true, false],
    [2, 5, true, false],
    [5, 7, true, false],
    [1, 3, true, true],
    [3, 7, true, true],
    [5, 3, true, true],
  ] as const) {
    const state = at(anchor, head);
    expect([anchor, head, touches(state, 2, 5), entered(state, 2, 5)]).toEqual([anchor, head, touched, open]);
  }
  const unplaced = at(0);
  expect([touches(unplaced, 0, 3), entered(unplaced, 0, 3)]).toEqual([false, false]);
  const locked = at(3, 3, [placed, EditorState.readOnly.of(true)]);
  expect([touches(locked, 2, 5), entered(locked, 2, 5)]).toEqual([true, false]);
});
