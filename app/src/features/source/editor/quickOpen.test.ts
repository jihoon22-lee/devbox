import { expect, test } from "vitest";
import { rankFiles } from "./quickOpenRanking";

const key = (root: string, path: string) => ({ root, path });
test("quick open deduplicates by complete key and promotes a recent match by one position", () => {
  const a = key("project:a", "src/read me.ts");
  const b = key("project:b", "src/read me.ts");
  const deep = key("project:a", "read me.ts/other.ts");
  const ranked = rankFiles("read me", [deep, b, a, a], [a], "project:a");
  expect(ranked).toEqual({ files: [a, deep], truncated: false });
  expect(rankFiles("", [], [b, a, a], "project:a").files).toEqual([a]);
  expect(rankFiles("가😀", [key("project:a", "가😀.ts")], [], "project:a").files).toHaveLength(1);
});

test("server order and fuzzy matches survive, without adding stale or unrelated recent files", () => {
  const root = "project:a";
  const files = ["src/ZooBar.ts", "zero/book.md", "zb.txt", "ZooBox.ts"].map((path) => key(root, path));
  const hits = files.map((file) => ({ ...file, title: null, line: null, snippet: file.path, rangesUtf16: [] }));
  const old = key(root, "zb-old.txt");
  const other = key("project:b", files[0]!.path);
  expect(rankFiles("zb", [other, ...hits, hits[0]!], [old, other], root).files).toStrictEqual(files);
  expect(rankFiles("zb", [], [old], root).files).toEqual([]);
  expect(rankFiles("  ", files, [other, old, old, hits[0]!], root).files).toStrictEqual([old, files[0]]);
});

test("consecutive recent hits cannot move any result by more than one position", () => {
  const root = "project:a";
  const files = ["a", "b", "c", "d", "e"].map((name) => key(root, `${name}.ts`));
  const [a, b, c, d, e] = files;
  expect(rankFiles("ts", files, files.slice(2).reverse(), root).files).toEqual([a, c, b, d, e]);
});

test("recency can reorder neighbors on either side but never replace the fifth server hit with the sixth", () => {
  const root = "project:a";
  const file = (rank: number) => key(root, `src/file${rank}.ts`);
  const files = [1, 2, 3, 4, 5, 6, 7, 8].map(file);
  const recent = [2, 6, 8].map(file);
  expect(rankFiles("file", files, recent, root).files).toEqual([2, 1, 3, 4, 5, 6, 8, 7].map(file));
});

test.each(["  READ ME  ", "설정　파일", "파일  📦"])(
  "a recent compact match cannot displace a literal substring for %s",
  (query) => {
    const root = "project:a";
    const name = query.trim().toLowerCase();
    const literal = key(root, `src/${name}.ts`);
    const compact = key(root, `src/${name.replace(/\s/g, "")}.ts`);
    const other = key(root, `lib/${name}.ts`);
    expect(rankFiles(query, [literal, compact], [compact], root).files).toEqual([literal, compact]);
    expect(rankFiles(query, [literal, other], [other], root).files).toEqual([other, literal]);
  },
);

test.each(["src/case-10.ts", "case-10.ts", "  SRC/Case-10.ts  ", "  Case-10.TS  "])(
  "an exact path or filename stays ahead of a recent fuzzy match for %s",
  (query) => {
    const root = "project:a";
    const exact = key(root, "src/case-10.ts");
    const recent = key(root, "src/case-100.ts");
    expect(rankFiles(query, [exact, recent], [recent], root).files).toEqual([exact, recent]);
  },
);

test.each([
  ["i data", "İ data.ts", "idata.ts"],
  ["ΟΣ test", "οσ test.ts", "οσtest.ts"],
  ["i.ts", "src/İ.ts", "src/i.tsx"],
  ["src/İ.ts", "src/i.ts", "src/İ.tsx"],
  ["ΟΣ", "doc/οσ", "doc/οσx"],
  ["𐐀.ts", "src/𐐨.ts", "src/𐐨.tsx"],
])("the literal %s keeps the daemon's per-character case folding", (query, name, other) => {
  const root = "project:a";
  const literal = key(root, name);
  const recent = key(root, other);
  expect(rankFiles(query, [literal, recent], [recent], root).files).toEqual([literal, recent]);
});

test.each([
  ["\u0085read me", "read me.ts", "readme.ts"],
  ["read me\u0085", "read me.ts", "readme.ts"],
  ["\uFEFFread me.ts", "\uFEFFread me.ts", "\uFEFFread me.tsx"],
  ["read me.ts\uFEFF", "read me.ts\uFEFF", "read me.ts\uFEFFx"],
])("recency respects the daemon's whitespace at the edges of %s", (query, name, other) => {
  const root = "project:a";
  const literal = key(root, `src/${name}`);
  const recent = key(root, `src/${other}`);
  expect(rankFiles(query, [literal, recent], [recent], root).files).toEqual([literal, recent]);
});
