import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { noteParser } from "../../markdown/language";
import { cellChange } from "./edit";
import { readTable, shown, written } from "./read";

test("400 edits keep one table, the other cells and every byte on undo", () => {
  let seed = 14151;
  const pick = (n: number) => (seed = (seed * 16807) % 2147483647) % n;
  const words = ["가", "a|b", "c\\", "\\|", "\u0060a|b\u0060", "[[가|나]]", "x", "한 글"];
  const word = () => words[pick(words.length)]!;
  for (let i = 0; i < 400; i++) {
    const columns = 2 + pick(6);
    const cells = Array.from({ length: 2 + pick(5) }, (_, r) =>
      Array.from({ length: r ? 1 + pick(columns) : columns }, word),
    );
    const lines = cells.map((row) => {
      const inside = row.map(written).join("  | ");
      return pick(2) ? "| " + inside + " |" : inside;
    });
    lines.splice(1, 0, Array.from({ length: columns }, () => ["--", ":-", "-:", ":-:"][pick(4)]).join(" | "));
    const note = lines.join("\n");
    const table = readTable(note);
    if (typeof table === "string") throw Error(table);
    const row = pick(cells.length),
      column = pick(columns),
      next = word() + "!";
    const tr = EditorState.create({ doc: note }).update({ changes: cellChange(table, row, column, next)! });
    const after = tr.newDoc.toString();
    const root = noteParser.parse(after).topNode;
    expect(root.firstChild?.name).toBe("Table");
    expect(root.firstChild?.to).toBe(after.length);
    const read = readTable(after);
    if (typeof read === "string") throw Error(read);
    const expected = cells[row]!;
    while (expected.length <= column) expected.push("");
    expected[column] = next;
    expect(read.rows.map((r) => r.cells.map((c) => shown(after.slice(c.from, c.to))))).toEqual(cells);
    expect(tr.changes.invert(tr.startState.doc).apply(tr.newDoc).toString()).toBe(note);
  }
});
