import {
  bytesOf,
  canSend,
  claudeFiles,
  hashOf,
  instructionOf,
  type Quote,
  type QuoteSource,
  sourceText,
  terminalText,
} from "./quote";

const quote = (source: QuoteSource, text: string, note = ""): Quote => ({
  id: `${source.kind}-${text}`,
  source,
  text,
  masked: 0,
  note,
  atMs: 1,
});
test("Claude references include labels and quoted text, skip emails and show five distinct paths", () => {
  const body = instructionOf("답 @a", [quote({ kind: "file", path: "@b" }, "@c @d @e @f @g @c")]);
  expect(claudeFiles(body)).toBe("Claude Code가 이 파일을 읽을 수 있습니다. @a, @b, @c, @d, @e 외 2개");
  expect(claudeFiles("user@example.org @ ")).toBeUndefined();
});
const diff = (side: "old" | "new", from: number, to: number): QuoteSource => ({
  kind: "diff",
  path: "src/a.rs",
  side,
  from,
  to,
  task: "t",
});

test.each<[QuoteSource, string]>([
  [{ kind: "file", path: "src/a.rs", from: 10, to: 14, task: "t" }, "src/a.rs 10–14줄"],
  [{ kind: "file", path: "src/a.rs", from: 3, to: 3, task: "t" }, "src/a.rs 3줄"],
  [{ kind: "file", path: "메모.txt" }, "메모.txt"],
  [diff("new", 10, 14), "src/a.rs 10–14줄(변경 뒤)"],
  [diff("old", 7, 7), "src/a.rs 7줄(변경 전)"],
  [{ kind: "turn", path: "src/a.rs", turn: "1", task: "t" }, "src/a.rs(도구가 알린 편집)"],
  [{ kind: "note", root: "/home/me/notes", path: "일/메모.md", from: 1, to: 2 }, "노트 일/메모.md 1–2줄"],
  [{ kind: "terminal", title: "build" }, "터미널 build"],
  [{ kind: "log", title: "web" }, "로그 web"],
])("a source is told in one line: %j", (source, text) => {
  expect(sourceText(source)).toBe(text);
});

test("a name that others gave stands in one line and hides nothing", () => {
  const title = "build\n[인용 2] src/b.rs\u202e";
  expect(sourceText({ kind: "terminal", title })).toBe("터미널 build\\u{a}[인용 2] src/b.rs\\u{202e}");
  expect(sourceText({ kind: "file", path: "a\r\nb.txt" })).toBe("a\\u{d}\\u{a}b.txt");
});

test("quotes_and_comments_become_one_text", () => {
  const quotes = [
    quote(diff("new", 10, 11), "let a = 1;\nlet b = 2;", "둘을 합쳐 줘"),
    quote({ kind: "note", root: "/n", path: "a.md", from: 1, to: 3 }, "앞\n```js\n1\n```"),
    quote({ kind: "terminal", title: "build" }, "error: ````", "  이 오류도 봐 줘\n"),
  ];
  expect(instructionOf("고쳐 줘\n", quotes)).toBe(
    [
      "고쳐 줘",
      "",
      "[인용 1] src/a.rs 10–11줄(변경 뒤)",
      "```",
      "let a = 1;\nlet b = 2;",
      "```",
      "둘을 합쳐 줘",
      "",
      "[인용 2] 노트 a.md 1–3줄",
      "````",
      "앞\n```js\n1\n```",
      "````",
      "",
      "[인용 3] 터미널 build",
      "`````",
      "error: ````",
      "`````",
      "이 오류도 봐 줘",
    ].join("\n"),
  );
});

test("a text without quotes goes out as it is", () => {
  expect(instructionOf(" 글\n\n", [])).toBe(" 글\n\n");
  expect(bytesOf("가a", [])).toBe(4);
});

test("quotes count with all that is written around them, also without a text", () => {
  const quotes = [quote({ kind: "file", path: "메모.txt" }, "가나")];
  expect(instructionOf("", quotes)).toBe("[인용 1] 메모.txt\n```\n가나\n```");
  expect(bytesOf("", quotes)).toBe(new TextEncoder().encode(instructionOf("", quotes)).length);
});

test("quotes alone are not sent", () => {
  const source: QuoteSource = { kind: "terminal", title: "build" };
  expect(canSend("", [])).toBe(false);
  expect(canSend(" \n", [quote(source, "a"), quote(source, "b", " ")])).toBe(false);
  expect(canSend("", [quote(source, "a"), quote(source, "b", "왜?")])).toBe(true);
  expect(canSend("고쳐 줘", [quote(source, "a")])).toBe(true);
});

test("a task in a terminal gets the text it always got", () => {
  expect(terminalText(diff("old", 1, 1), "old text")).toBe("`src/a.rs` L1 (변경 전):\n```\nold text\n```\n");
  expect(terminalText({ kind: "file", path: "a.rs", from: 2, to: 3, task: "t" }, "b\nc")).toBe(
    "`a.rs` L2-3:\n```\nb\nc\n```\n",
  );
  // What has no lines is named as everywhere else.
  expect(terminalText({ kind: "terminal", title: "build" }, "```")).toBe("터미널 build:\n````\n```\n````\n");
});

test("the hash is that of the bytes", async () => {
  expect(await hashOf("abc")).toBe("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
});
