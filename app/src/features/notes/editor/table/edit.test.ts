import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { EditorState } from "@codemirror/state";
import { expect, test } from "vitest";
import { cellChange, type TableEdit, tableChange } from "./edit";
import { readTable, shown, written } from "./read";

const fixture = (file: string) =>
  readFileSync(resolve(__dirname, "../../../../../../crates/notes/tests/fixtures", file), "utf8");
const edits: {
  note: string;
  do: { row: number; column: number; next?: string; edit?: TableEdit } | { source: "long" };
  after: string;
}[] = JSON.parse(fixture("table-edits.json"));

test.each(edits)("writes $do and leaves the rest in place", ({ note, do: action, after }) => {
  const table = readTable(note);
  if ("source" in action) {
    expect(table).toBe(action.source);
    expect(after).toBe(note);
    return;
  }
  const { row, column, next, edit } = action;
  if (typeof table === "string") throw Error(table);
  const changes = edit ? tableChange(table, edit, row, column)?.changes : cellChange(table, row, column, next!);
  expect(changes).not.toBeNull();
  expect(EditorState.create({ doc: note }).update({ changes: changes! }).newDoc.toString()).toBe(after);
});
test("round trips bars and preceding slashes, also inside code and aliases", () => {
  for (let n = 0; n < 10; n++) {
    const x = "a" + "\\".repeat(n) + "|b|c\\";
    expect(shown(written(x))).toBe(x);
    expect(written(shown(written(x)))).toBe(written(x));
  }
});
test("a tab and Unicode spaces are content, only Markdown padding is skipped", () => {
  const raw = "\u3000a\tb\u00a0";
  expect(written(shown(raw))).toBe(raw);
  for (const space of ["\u3000", "\u00a0"]) {
    expect(readTable("|a|b|\n|-|-|\n" + space + "| B | C")).toBe("long");
    expect(readTable("|a|b|\n|-|-|\n| A | B |" + space)).toBe("long");
  }
});
test("a raw code pipe uses a spare column or leaves an overlong row in source", () => {
  const body = "\n| `c|d` | 2 |";
  expect(readTable("|a|b|\n|-|-|" + body)).toBe("long");
  const spare = readTable("|a|b|c|\n|-|-|-|" + body);
  if (typeof spare === "string") throw Error(spare);
  expect(spare.rows[1]!.cells.map((c) => spare.text.slice(c.from, c.to))).toEqual(["`c", "d`", "2"]);
});
test("tables that stay source", () => {
  expect(readTable(fixture("awkward/tables.md").split("\n\n")[0]!)).toBe("long");
  expect(readTable("|a|b|\n|-|-|\n|a\\\\|b|")).toBe("slash");
  const full = "|a".repeat(10) + "|\n" + "|-".repeat(10) + "|";
  expect(typeof readTable(full + "\n|1|".repeat(200))).toBe("object");
  expect(readTable(full + "\n|1|".repeat(201))).toBe("big");
  expect(readTable("|a".repeat(11) + "|\n" + "|-".repeat(11) + "|" + "\n|1|".repeat(200))).toBe("big");
});
