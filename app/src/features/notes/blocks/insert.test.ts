import { type EditorState, Text } from "@codemirror/state";
import { expect, test } from "vitest";
import { frontEnd } from "../markdown/front";
import { noteParser } from "../markdown/language";
import { blockEntries } from "./entries";
import { insertable, lead, place, type Spot, whyNone } from "./insert";
import { after, blockIn, lines, open } from "./test-notes";

const entry = (name: string) => {
  const found = blockEntries.find((one) => one.name === name || one.id === name);
  if (!found) throw new Error(`No entry ${name}`);
  return found;
};
/** The note after the block is put in there with its cursor, or null; one undo gives back the note as it was. */
function put(state: EditorState, spot: Spot, name: string): string | null {
  const placed = place(state, spot, entry(name));
  return placed && after(state, { spec: { changes: placed.changes, selection: { anchor: placed.cursor } } });
}
/** `/표` at the cursor, as it was typed. */
function typed(marked: string): { state: EditorState; spot: Spot } {
  const at = lines(marked).indexOf("¦");
  return { state: open(marked.replace("¦", "/표¦")), spot: { at: "slash", from: at, to: at + 2 } };
}

const FENCE = "```";
const TABLE = "| ¦ |  |⏎|---|---|⏎|  |  |";

test.each([
  ["가⏎¦⏎나", "제목 2단계", "가⏎## ¦⏎나"],
  ["가⏎¦⏎나", "글머리표", "가⏎⏎- ¦⏎⏎나"],
  ["가⏎¦⏎나", "인용", "가⏎> ¦⏎⏎나"],
  ["가⏎¦⏎나", "표", `가⏎${TABLE}⏎⏎나`],
  ["가⏎¦⏎나", "구분선", "가⏎⏎---⏎¦⏎⏎나"],
  ["가⏎¦⏎나", "본문", "가⏎⏎¦⏎⏎나"],
  ["- 가⏎¦", "표", `- 가⏎⏎${TABLE}`],
  ["- ¦", "표", "- | ¦ |  |⏎  |---|---|⏎  |  |  |"],
  ["- ¦", "구분선", null],
  ["- 가⏎- ¦⏎- 나", "코드", `- 가⏎- ${FENCE}⏎  ¦⏎  ${FENCE}⏎- 나`],
  ["1. 가⏎¦⏎2. 나", "순서 있는 목록", "1. 가⏎2. ¦⏎3. 나"],
  ["1. 가⏎¦⏎2. 나", "글머리표", "1. 가⏎- ¦⏎2. 나"],
  ["> [!NOTE] 제목⏎> ¦", "글머리표", "> [!NOTE] 제목⏎> ⏎> - ¦"],
  ["¦⏎⏎가⏎⏎---⏎나", "구분선", "⏎---⏎¦⏎⏎가⏎⏎---⏎나"],
  // The blank line above has no blanks of its own.
  ["- 가⏎⏎  나⏎  ¦", "구분선", "- 가⏎⏎  나⏎⏎  ---⏎  ¦"],
])("%s with %s from the slash", (marked, name, wanted) => {
  const { state, spot } = typed(marked);
  expect(put(state, spot, name)).toBe(wanted);
  expect(insertable(state, spot).has(entry(name).id)).toBe(wanted !== null);
});

test.each([
  ["가⏎⏎나⏎", "가", "제목 2단계", "가⏎⏎## ¦⏎⏎나⏎"],
  ["- 가⏎  - 안⏎- 나⏎", "가", "글머리표", "- 가⏎  - 안⏎- ¦⏎- 나⏎"],
  ["- 가⏎  - 안⏎  - 속⏎", "안", "인용", "- 가⏎  - 안⏎⏎  > ¦⏎  - 속⏎"],
  ["9. 가⏎10. 나⏎    - 안⏎", "가", "순서 있는 목록", "9. 가⏎10. ¦⏎11. 나⏎    - 안⏎"],
  ["- 가⏎- 나⏎", "가", "본문", "- 가⏎⏎¦⏎- 나⏎"],
  ["가", "가", "코드", `가⏎⏎${FENCE}⏎¦⏎${FENCE}`],
  ["가⏎# 나⏎", "가", "제목 2단계", "가⏎⏎## ¦⏎# 나⏎"],
  ["# 가⏎나⏎", "가", "표", `# 가⏎⏎${TABLE}⏎⏎나⏎`],
  ["- 가⏎  - 안⏎- 나⏎", "안", "할 일", "- 가⏎  - 안⏎  - [ ] ¦⏎- 나⏎"],
  ["- 가⏎- 나⏎", "가", "제목 2단계", "- 가⏎⏎## ¦⏎- 나⏎"],
  ["> 가⏎나⏎⏎다⏎", "가", "글머리표", "> 가⏎나⏎⏎- ¦⏎⏎다⏎"],
  ["가⏎⏎나⏎", "가", "구분선", "가⏎⏎---⏎¦⏎⏎나⏎"],
])("%s with %s below, %s", (note, needle, name, wanted) => {
  const state = open(note);
  const spot: Spot = { at: "below", unit: blockIn(state, needle) };
  expect(put(state, spot, name)).toBe(wanted);
  expect(insertable(state, spot).has(entry(name).id)).toBe(true);
});

// A new item is one of the list it comes into.
test.each([
  ["1. 가⏎1. 나⏎", "나", "number", "1. 가⏎1. 나⏎1. ¦⏎"],
  ["1. 가⏎1. 나⏎", "가", "number", "1. 가⏎1. ¦⏎1. 나⏎"],
  ["1. 가⏎", "가", "number", "1. 가⏎2. ¦⏎"],
  ["3) 가⏎4) 나⏎", "가", "number", "3) 가⏎4) ¦⏎5) 나⏎"],
  ["2. 가⏎5. 나⏎", "가", "number", "2. 가⏎3. ¦⏎5. 나⏎"],
  ["* 가⏎* 나⏎", "가", "bullet", "* 가⏎* ¦⏎* 나⏎"],
  ["+ 가⏎", "가", "task", "+ 가⏎+ [ ] ¦⏎"],
  ["- 가⏎  1. 안⏎  2. 속⏎", "안", "number", "- 가⏎  1. 안⏎  2. ¦⏎  3. 속⏎"],
])("%s below %s: the mark of a new %s", (note, needle, name, wanted) => {
  const state = open(note);
  expect(put(state, { at: "below", unit: blockIn(state, needle) }, name)).toBe(wanted);
});

test("an item above the first one takes its number", () => {
  const { state, spot } = typed("가⏎⏎¦⏎1. 나⏎2. 다");
  expect(put(state, spot, "number")).toBe("가⏎⏎1. ¦⏎2. 나⏎3. 다");
});

test("a blank line is a place, and an open fence, the front matter and the part that Devbox writes are none", () => {
  const free = open("가⏎⏎¦⏎⏎나");
  const line: Spot = { at: "line", from: free.selection.main.head, to: free.selection.main.head };
  expect(put(free, line, "h1")).toBe("가⏎⏎# ¦⏎⏎나");

  const none = (note: string, needle: string) => {
    const state = open(note);
    const spot: Spot = { at: "below", unit: blockIn(state, needle) };
    expect([...insertable(state, spot)]).toEqual([]);
    expect(blockEntries.map((one) => place(state, spot, one))).toEqual(blockEntries.map(() => null));
    return whyNone(state, spot);
  };
  expect(none(`가⏎⏎${FENCE}⏎나⏎`, "나")).toBe("openFence");
  expect(none("---⏎title: 가⏎---⏎나", "title")).toBe("front");
  expect(none("<!-- devbox:summary:pc:2026-12-25 -->⏎- 가⏎- 나⏎<!-- /devbox:summary -->⏎", "- 가")).toBe("summary");
  const code = open(`${FENCE}⏎가⏎¦⏎⏎나`);
  const at = code.selection.main.head;
  expect(whyNone(code, { at: "line", from: at, to: at })).toBe("openFence");
});

test("where the block begins, and whether it is in no other one", () => {
  const { state, spot } = typed("가⏎¦");
  expect(place(state, spot, entry("표"))).toMatchObject({ start: 2, cursor: 4, top: true });
  expect(place(state, spot, entry("글머리표"))).toMatchObject({ start: 3, cursor: 5, top: true });
  const item = typed("- ¦");
  expect(place(item.state, item.spot, entry("표"))).toMatchObject({ start: 2, cursor: 4, top: false });
});

test.each([
  ["", ""],
  ["  ", "  "],
  ["- ", "  "],
  ["> - ", ">   "],
  [">- ", ">   "],
  ["> > ", "> > "],
  ["12. ", "    "],
  ["-\t", " \t"],
  ["- [ ] ", null],
  ["말 ", null],
  ["-", null],
])("the further lines behind %j begin with %j", (before, wanted) => {
  expect(lead(before)).toBe(wanted);
});

const PLACES = {
  "an empty note": "¦",
  "between two blocks": "가⏎⏎¦⏎⏎나",
  "right below a text": "가⏎¦",
  "right above a text": "¦⏎나",
  "between two lines of a text": "가⏎¦⏎나",
  "below a heading": "# 가⏎¦⏎나",
  "above a table": "¦⏎| a |⏎|---|⏎| 1 |",
  "below a fence": `${FENCE}⏎x⏎${FENCE}⏎¦⏎나`,
  "an item": "- ¦",
  "the item in the middle": "- 가⏎- ¦⏎- 나",
  "a numbered item": "1. 가⏎2. ¦⏎3. 나",
  "an item in an item": "- 가⏎  - ¦⏎- 나",
  "the second text of an item": "- 가⏎⏎  ¦⏎- 나",
  "right below an item": "- 가⏎¦",
  "right above a list": "¦⏎- 가",
  "a task": "- [ ] ¦",
  "a quote": "> ¦",
  "between two lines of a quote": "> 가⏎> ¦⏎> 나",
  "in a callout": "> [!NOTE] 제목⏎> ¦",
  "a list in a quote": "> - ¦",
  "behind a word": "말 ¦",
  "the first line, a rule further down": "¦⏎⏎가⏎⏎---⏎나",
  "below the front matter": "---⏎title: 가⏎---⏎¦⏎나",
};
const NODES: Record<string, string> = {
  text: "Paragraph",
  bullet: "BulletList",
  number: "OrderedList",
  task: "Task",
  quote: "Blockquote",
  callout: "Blockquote",
  fold: "Blockquote",
  table: "Table",
  code: "FencedCode",
  diagram: "FencedCode",
  database: "FencedCode",
  rule: "Paragraph",
};

test.each(Object.entries(PLACES))("%s: each block that is offered is what is typed into then", (_, marked) => {
  const { state, spot } = typed(marked);
  const can = insertable(state, spot);
  expect(can.size === 0).toBe(marked.startsWith("- [ ]") || marked.startsWith("말"));
  const front = frontEnd(state.doc);
  const around = lines(marked).replace("¦", "").split("\n");
  for (const one of blockEntries) {
    const placed = place(state, spot, one);
    expect(!!placed, one.name).toBe(can.has(one.id));
    if (!placed) continue;
    // `after` undoes it.
    const spec = { changes: placed.changes, selection: { anchor: placed.cursor } };
    const [before = "", behind = ""] = lines(after(state, { spec })).split("¦");
    const note = `${before}글${behind}`;
    expect(frontEnd(Text.of(note.split("\n"))), one.name).toBe(front);
    // Not asked of the code that is tested: the lines around it are all there, and the letter is in the block.
    let from = 0;
    const unnumbered = (text: string) => text.replace(/\d+\./g, "1.");
    for (const line of around.map((line) => unnumbered(line.trimEnd())).filter(Boolean)) {
      from = unnumbered(note).indexOf(line, from);
      expect(from, `${one.name}: ${line}`).toBeGreaterThanOrEqual(0);
      from += line.length;
    }
    const names: string[] = [];
    let node = noteParser.parse(note).topNode.resolveInner(before.length, 1) as {
      name: string;
      parent: unknown;
    } | null;
    for (; node; node = node.parent as typeof node) names.push(node.name);
    expect(names, one.name).toContain(NODES[one.id] ?? `ATXHeading${one.id.slice(1)}`);
  }
});

test.each([
  ["- ¦", false],
  ["> ¦", false],
  ["~~~devbox-db⏎{}⏎~~~⏎⏎¦", false],
  ["> ~~~devbox-db⏎> {}⏎> ~~~⏎⏎¦", true],
  ["~~~text⏎devbox-db⏎~~~⏎⏎¦", true],
] as const)("database placement considers only top-level fences in %s", (marked, allowed) => {
  const { state, spot } = typed(marked);
  expect(insertable(state, spot).has("database")).toBe(allowed);
  expect(!!place(state, spot, entry("database"))).toBe(allowed);
});
