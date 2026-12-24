import { expect, test } from "vitest";
import type { TreeItem } from "../../rpc/gen/rpc";
import { type ListInput, listRows } from "./listRows";
import { treeRows } from "./treeRows";

const items: TreeItem[] = [
  { path: "운영/장애/plan.md", dir: false, title: "장애 계획" },
  { path: "a.md", dir: false, title: "" },
];
const tree = treeRows(items, new Set());
const input = (more: Partial<ListInput> = {}): ListInput => ({
  items,
  tree,
  whole: true,
  favorites: ["운영/장애/plan.md", "gone.md"],
  recent: ["a.md"],
  closed: new Set(),
  allRecent: false,
  ...more,
});
const notes = (rows: ReturnType<typeof listRows>) => rows.flatMap((row) => (row.kind === "note" ? [row] : []));

test("favourites, recent and folders come in three groups", () => {
  const rows = listRows(input());
  expect(rows.flatMap((row) => (row.kind === "group" ? [row.label] : []))).toEqual(["즐겨찾기", "최근", "폴더"]);
  expect(notes(rows)).toEqual([
    {
      kind: "note",
      group: "favorites",
      path: "운영/장애/plan.md",
      title: "장애 계획",
      folder: "운영/장애",
      gone: false,
    },
    { kind: "note", group: "favorites", path: "gone.md", title: "gone", folder: "", gone: true },
    { kind: "note", group: "recent", path: "a.md", title: "a", folder: "", gone: false },
  ]);
  expect(rows.slice(-tree.length)).toEqual(tree.map((row) => ({ kind: "tree", ...row })));
});

test("a tree that is cut, still being read or incomplete marks nothing as gone", () => {
  // `whole` is false in all three cases.
  expect(notes(listRows(input({ whole: false }))).filter((row) => row.gone)).toEqual([]);
});

test("with both lists empty the rows are those of the tree alone", () => {
  expect(listRows(input({ favorites: [], recent: [] }))).toEqual(tree.map((row) => ({ kind: "tree", ...row })));
});

test("an empty group keeps its head while the other has notes", () => {
  const rows = listRows(input({ favorites: [] }));
  expect(rows.slice(0, 2).map((row) => row.kind === "group" && row.id)).toEqual(["favorites", "recent"]);
});

test("a closed group keeps only its head", () => {
  const rows = listRows(input({ closed: new Set(["favorites", "recent", "folders"] as const) }));
  expect(rows.map((row) => row.kind === "group" && !row.open)).toEqual([true, true, true]);
});

test("five recent notes show until all are asked for", () => {
  const recent = Array.from({ length: 8 }, (_, i) => `${i}.md`);
  const few = listRows(input({ favorites: [], recent }));
  expect(notes(few)).toHaveLength(5);
  expect(few).toContainEqual({ kind: "more", count: 3 });
  const all = listRows(input({ favorites: [], recent, allRecent: true }));
  expect(notes(all)).toHaveLength(8);
  expect(all.some((row) => row.kind === "more")).toBe(false);
});
