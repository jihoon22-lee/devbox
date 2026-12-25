import { RpcError } from "../../../rpc/client";
import type { FolderHit, FolderHits } from "../../../rpc/gen/rpc";
import { pathSource, writtenPath } from "./pathSource";

const file = (path: string): FolderHit => ({ path, kind: "file" });
const folder = (path: string): FolderHit => ({ path, kind: "directory" });

describe("at", () => {
  const { at } = pathSource({ find: async () => undefined });
  /** `|` is the cursor. */
  const line = (text: string, first = true) => {
    const [before = "", after = ""] = text.split("|");
    return at({ before, after, first });
  };
  test.each([
    ["@|", { from: 0, to: 1, query: "" }],
    ["보기 @src/m|", { from: 3, to: 9, query: "src/m" }],
    ["보기 @src/m|ain.rs 뒤", { from: 3, to: 15, query: "src/m" }],
    ["(@a|", { from: 1, to: 3, query: "a" }],
    ["[@a|", { from: 1, to: 3, query: "a" }],
    ["a@b|", undefined],
    ["a@b.com|", undefined],
    ["|@a", undefined],
    ["@a |", undefined],
    ['@"내 메|', { from: 0, to: 5, query: "내 메" }],
    ['@"내 메|모.md" 읽어', { from: 0, to: 10, query: "내 메" }],
    ['@"내 |"', { from: 0, to: 5, query: "내 " }],
    ['@"내 메모.md" 뒤|', undefined],
    ['@"내 메모.md"|', undefined],
    // Without its closing stroke the word ends at a space, so a pick leaves the rest of the line.
    ['@"ab| 그리고 "x" 끝', { from: 0, to: 4, query: "ab" }],
    ['@"a b" @c|', { from: 7, to: 9, query: "c" }],
    // A closing bracket without its opening one and punctuation at the end are not part of the word.
    ["(see @sr|)", { from: 5, to: 8, query: "sr" }],
    ["@sr|,", { from: 0, to: 3, query: "sr" }],
    ["@sr|), 그리고", { from: 0, to: 3, query: "sr" }],
    ["@sr|;:", { from: 0, to: 3, query: "sr" }],
    ["[@a|b]", { from: 1, to: 4, query: "a" }],
    ["@a(b|)", { from: 0, to: 5, query: "a(b" }],
    ["@src/(gro|up)/x.ts", { from: 0, to: 17, query: "src/(gro" }],
    ["@a|,b", { from: 0, to: 4, query: "a" }],
  ])("%s", (text, place) => expect(line(text)).toEqual(place));

  test("in the second line as well", () => expect(line("@a|", false)).toEqual({ from: 0, to: 2, query: "a" }));
});

test.each([
  [file("src/main.rs"), "@src/main.rs "],
  [file("docs/내 메모.md"), '@"docs/내 메모.md" '],
  [file("a\u3000b"), '@"a\u3000b" '],
  [folder("docs"), "@docs/ "],
  [folder("내 폴더"), '@"내 폴더/" '],
  // As the daemon gave it, also with a character that is not seen.
  [file("a\u202eb"), "@a\u202eb "],
  [file('a"b.md'), undefined],
  [file("a\nb"), undefined],
  [file("a\tb"), undefined],
  [file("a\u007fb"), undefined],
])("writtenPath of %j", (hit, written) => expect(writtenPath(hit)).toBe(written));

describe("find", () => {
  const found = (answer: () => Promise<FolderHits | undefined>) => pathSource({ find: answer }).find("q");
  const of = (items: FolderHit[], truncated = false) => found(async () => ({ items, truncated }));

  test("the name, the folder above it, and what is written, in the order of the daemon", async () => {
    await expect(of([file("docs/a/내 메모.md"), folder("src"), file('x"y'), file("z\u202e.md")])).resolves.toEqual({
      items: [
        { label: "내 메모.md", detail: "docs/a", insert: '@"docs/a/내 메모.md" ' },
        { label: "src/", detail: undefined, insert: "@src/ " },
        { label: "z\\u{202e}.md", detail: undefined, insert: "@z\u202e.md " },
      ],
    });
  });

  test("nothing fits", async () => {
    await expect(of([])).resolves.toEqual({ items: [], note: "맞는 파일이 없습니다." });
  });

  test("only a part was searched", async () => {
    await expect(of([file("a")], true)).resolves.toMatchObject({ note: "파일이 많아 일부만 찾음" });
  });

  test("only a part was searched, and nothing of it fits", async () => {
    await expect(of([], true)).resolves.toEqual({
      items: [],
      note: "파일이 많아 일부만 찾았습니다. 맞는 파일이 없습니다.",
    });
  });

  test("a refusal becomes a note", async () => {
    await expect(
      found(async () => {
        throw new RpcError("folders.not_found");
      }),
    ).resolves.toEqual({ items: [], note: "폴더 보기가 닫혔습니다. 다시 열어 주세요." });
  });

  test("an answer that was dropped stays dropped", async () => {
    await expect(found(async () => undefined)).resolves.toBeUndefined();
  });
});
