import { history, undo } from "@codemirror/commands";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { EditorState, type TransactionSpec } from "@codemirror/state";
import { expect, test } from "vitest";
import { inLine, lines } from "../blocks/test-notes";
import { noteLanguage } from "../markdown/language";
import { canFold, foldAround, foldAt, folding, folds, setFold } from "./folds";

const language = await noteLanguage();

/** The note, read to its end. `⏎` is a line break. */
function open(note: string): EditorState {
  const state = EditorState.create({ doc: lines(note), extensions: [language, history(), folds] });
  return read(state);
}
function read(state: EditorState): EditorState {
  ensureSyntaxTree(state, state.doc.length, 10_000);
  return state.update({}).state;
}
const after = (state: EditorState, ...specs: TransactionSpec[]) => read(state.update(...specs).state);

/** For each line that can be folded what it hides, from the end of the line on. */
function hides(note: string): [line: string, hidden: string][] {
  const state = open(note);
  const found: [string, string][] = [];
  for (let number = 1; number <= state.doc.lines; number++) {
    const line = state.doc.line(number);
    const fold = foldAt(state, line.to);
    expect(fold).toEqual(foldAt(state, line.from));
    if (!fold) continue;
    expect(fold).toMatchObject({ at: line.from, from: line.to });
    found.push([line.text, inLine(state.sliceDoc(fold.from, fold.to))]);
  }
  return found;
}

test.each<[string, [string, string][]]>([
  ["# 가⏎글⏎⏎둘⏎", [["# 가", "⏎글⏎⏎둘"]]],
  [
    "# 가⏎하나⏎## 나⏎둘⏎### 다⏎셋⏎## 라⏎넷⏎⏎# 마⏎다섯",
    [
      ["# 가", "⏎하나⏎## 나⏎둘⏎### 다⏎셋⏎## 라⏎넷⏎"],
      ["## 나", "⏎둘⏎### 다⏎셋"],
      ["### 다", "⏎셋"],
      ["## 라", "⏎넷⏎"],
      ["# 마", "⏎다섯"],
    ],
  ],
  // A deeper heading above does not end at a higher one that is deeper than the first.
  [
    "### 가⏎하나⏎## 나⏎둘",
    [
      ["### 가", "⏎하나"],
      ["## 나", "⏎둘"],
    ],
  ],
  // Nothing under it, or only blank lines.
  ["# 가", []],
  ["# 가⏎⏎⏎", []],
  ["# 가⏎⏎# 나⏎⏎글", [["# 나", "⏎⏎글"]]],
  ["# 가⏎## 나", [["# 가", "⏎## 나"]]],
  // An underlined heading ends a section and has no fold of its own.
  ["# 가⏎글⏎⏎나⏎===⏎⏎둘", [["# 가", "⏎글⏎"]]],
  ["# 가⏎글⏎⏎나⏎---⏎⏎둘", [["# 가", "⏎글⏎⏎나⏎---⏎⏎둘"]]],
  // Blank lines at the end of the note stay.
  ["  ## 가 ##⏎글⏎⏎⏎", [["  ## 가 ##", "⏎글"]]],
  ["# ⏎글", [["# ", "⏎글"]]],
  // No headings: in code, in a list, in a quote, in the front matter.
  ["# 가⏎```⏎# 나⏎```⏎끝", [["# 가", "⏎```⏎# 나⏎```⏎끝"]]],
  ["# 가⏎```⏎# 나⏎", [["# 가", "⏎```⏎# 나"]]],
  ["- # 가⏎  글⏎⏎> # 나⏎> 글", []],
  ["---⏎# 가⏎tags: 나⏎---⏎# 다⏎글", [["# 다", "⏎글"]]],
  // A callout with a sign, to its last line.
  ["> [!NOTE]- 가⏎> 하나⏎이어진⏎⏎글", [["> [!NOTE]- 가", "⏎> 하나⏎이어진"]]],
  [
    "# 가⏎> [!모름]+⏎>⏎> - 하나⏎>⏎# 나",
    [
      ["# 가", "⏎> [!모름]+⏎>⏎> - 하나⏎>"],
      ["> [!모름]+", "⏎>⏎> - 하나⏎>"],
    ],
  ],
  ["> [!NOTE]- 가⏎⏎> [!NOTE] 나⏎> 글⏎⏎- > [!NOTE]- 다⏎  > 글⏎⏎> 라⏎> [!NOTE]- 마⏎> 글", []],
])("what the headings and callouts of %j hide", (note, want) => {
  expect(hides(note)).toEqual(want);
  const state = open(note);
  const { doc } = state;
  const buttons: string[] = [];
  for (let node = syntaxTree(state).topNode.firstChild; node; node = node.nextSibling)
    if (canFold(doc, node) && !note.startsWith("---")) buttons.push(doc.lineAt(node.from).text);
  if (!note.startsWith("---")) expect(buttons).toEqual(want.map(([line]) => line));
});

test.each([
  ["# 가⏎글¦", "# 가"],
  ["# 가¦⏎글", "# 가"],
  ["# 가⏎## 나⏎글⏎¦⏎", "## 나"],
  ["# 가⏎글⏎## 나¦", "# 가"],
  ["# 가⏎### 나⏎글⏎## 다⏎## 라⏎¦글", "## 라"],
  ["# 가⏎하나⏎⏎## 나⏎둘⏎⏎다⏎---⏎¦셋", "# 가"],
  ["글¦⏎# 가⏎글", null],
  ["# 가⏎하나⏎⏎나⏎===⏎¦둘", null],
  ["# 가⏎> [!NOTE]- 나⏎> ¦글⏎⏎둘", "> [!NOTE]- 나"],
  ["# 가⏎> [!NOTE]- ¦나⏎> 글⏎⏎둘", "> [!NOTE]- 나"],
  ["# 가⏎> [!NOTE]- 나⏎> 글⏎⏎¦둘", "# 가"],
  ["# 가⏎> [!NOTE] 나⏎> ¦글", "# 가"],
  ["> [!NOTE]+ 나⏎> 글⏎¦", null],
])("the innermost fold around the cursor in %j is %j", (marked, want) => {
  const at = lines(marked).indexOf("¦");
  const state = open(marked.replace("¦", ""));
  const fold = foldAround(state, at);
  expect(fold && state.doc.lineAt(fold.at).text).toBe(want);
});

const NOTE = "# 가⏎글⏎⏎## 나⏎둘⏎";
const shut = (state: EditorState, line: number, closed = true) =>
  after(state, { effects: setFold.of({ at: state.doc.line(line).from, closed }) });
/** The lines that the user has set. */
const set = (state: EditorState) =>
  [...state.field(folds)].map((at) => {
    const line = state.doc.lineAt(at);
    return line.from === at ? line.text : `inside ${line.text}`;
  });

test("a heading is open until the user folds it, and open again when he unfolds it", () => {
  const first = open(NOTE);
  expect(foldAt(first, 0)?.closed).toBe(false);
  const state = shut(first, 4);
  expect([foldAt(state, 0)?.closed, foldAt(state, state.doc.line(4).to)?.closed]).toEqual([false, true]);
  expect(set(state)).toEqual(["## 나"]);
  expect(set(shut(state, 4, false))).toEqual([]);
  // Nothing about folds: the same set, so that nothing is drawn again.
  expect(state.update({ selection: { anchor: 3 } }).state.field(folds)).toBe(state.field(folds));
});

test("a callout is folded as its sign says until the user sets it otherwise", () => {
  const note = "> [!NOTE]- 가⏎> 글⏎⏎> [!NOTE]+ 나⏎> 글";
  const first = open(note);
  const closed = (state: EditorState) => [1, 4].map((line) => foldAt(state, state.doc.line(line).from)?.closed);
  expect([closed(first), set(first)]).toEqual([[true, false], []]);
  const other = shut(shut(first, 1, false), 4);
  expect([closed(other), set(other)]).toEqual([
    [false, true],
    ["> [!NOTE]- 가", "> [!NOTE]+ 나"],
  ]);
  const back = shut(shut(other, 1), 4, false);
  expect([closed(back), set(back)]).toEqual([[true, false], []]);
  // The text of it changes: it stays as the user has set it. With its first letter gone the sign counts again.
  const at = other.doc.line(4).from;
  expect(closed(after(other, { changes: { from: at + 13, insert: "다" } }))).toEqual([false, true]);
  const less = after(other, { changes: { from: at, to: at + 1, insert: ">" } });
  expect([closed(less), less.doc.eq(first.doc)]).toEqual([[false, false], true]);
});

test("a fold goes with its line, and is forgotten with the first letter of it", () => {
  const state = shut(open(NOTE), 4);
  const at = state.doc.line(4).from;
  const insert = (from: number, insert: string) => after(state, { changes: { from, insert } });
  expect(set(insert(0, "앞 글\n\n"))).toEqual(["## 나"]);
  expect(set(insert(at, "새 줄\n"))).toEqual(["## 나"]);
  expect(set(insert(at + 4, "다"))).toEqual(["## 나다"]);

  const less = after(state, { changes: { from: at, to: at + 1 } });
  expect(less.doc.line(4).text).toBe("# 나");
  expect(set(less)).toEqual([]);
  let back = less;
  undo({ state: less, dispatch: (tr) => (back = read(tr.state)) });
  expect(back.doc.eq(state.doc)).toBe(true);
  expect(set(back)).toEqual([]);

  // A change above and its undo leave it.
  const more = insert(0, "앞 글\n\n");
  undo({ state: more, dispatch: (tr) => (back = read(tr.state)) });
  expect(set(back)).toEqual(["## 나"]);
});

test("an effect goes with a change that is made together with it", () => {
  const state = open(NOTE);
  const { from } = state.doc.line(4);
  const next = after(
    state,
    { effects: setFold.of({ at: from, closed: true }) },
    { changes: { from: 0, insert: "앞\n" } },
  );
  expect(set(next)).toEqual(["## 나"]);
});

test("a cursor in what is folded goes to the end of the line that stays", () => {
  const state = open("# 가⏎글 하나⏎⏎끝⏎⏎# 나");
  const fold = foldAt(state, 0)!;
  const goes = (anchor: number, head = anchor) => {
    const now = state.update({ selection: { anchor, head } }).state;
    const { main } = now.update(folding(now, fold, true)).state.selection;
    return [main.anchor, main.head];
  };
  const { from, to } = fold;
  expect(goes(1)).toEqual([1, 1]);
  expect(goes(from)).toEqual([from, from]);
  expect(goes(from + 2)).toEqual([from, from]);
  expect(goes(to)).toEqual([from, from]);
  expect(goes(to + 1)).toEqual([to + 1, to + 1]);
  expect(goes(1, from + 2)).toEqual([from, from]);
  expect(goes(to + 1, from + 2)).toEqual([from, from]);
  // All of it is selected, and stays so.
  expect(goes(0, to + 1)).toEqual([0, to + 1]);
  expect(goes(from, to)).toEqual([from, to]);
  // Unfolding leaves the cursor alone.
  expect(state.update(folding(state, fold, false)).selection).toBeUndefined();
});
