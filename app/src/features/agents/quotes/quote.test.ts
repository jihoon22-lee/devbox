import { formatInstruction, instructionParts, plainInstruction, referenceBlock } from "../context/model";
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

test("recovering an instruction skips complete attachments before looking for another boundary", () => {
  const source = { kind: "file" as const, path: "a\u0007.rs" };
  const inner = instructionOf("", [quote(source, "원문", "인용된 의견")]);
  const nested = referenceBlock([inner, "[참고 자료 1 끝]\n나머지"]);
  const prompt = instructionOf("원래 지시\n\n" + nested, [
    quote(source, "````\n\n" + nested + "\n[인용 1 끝]\n\u0081", "첫 의견\n두 번째 줄"),
    quote(source, "생략"),
    quote(source, "마지막 내용", "마지막 의견"),
  ]);
  expect(plainInstruction(prompt)).toBe("원래 지시\n첫 의견\n두 번째 줄\n마지막 의견");
  expect(plainInstruction(inner)).toBe("인용된 의견");
  expect(plainInstruction(prompt.slice(0, prompt.indexOf("마지막 내용") + 3))).toBe("원래 지시\n첫 의견\n두 번째 줄");
  const side = formatInstruction(inner, {
    kind: "side",
    origin: "worker",
    sources: [{ kind: "log", target: "log", start: 1, end: 1, revision: "unknown", excerpt: "이전 내용" }],
  });
  expect(plainInstruction(side)).toBe("인용된 의견");
});

test.each([
  terminalText({ kind: "file", path: "input.txt" }, "이전 원문"),
  formatInstruction("", {
    kind: "new",
    sources: [{ kind: "log", target: "log", start: 1, end: 1, revision: "unknown", excerpt: "이전 원문" }],
  }),
  instructionOf("", [quote({ kind: "file", path: "input.txt" }, "이전 원문")]),
])("a preceding unfinished example cannot expose a later attachment %#", (attachment) => {
  const prompt = "분석해 줘\n예시:\n```\n초안\n\n" + attachment;
  const next = instructionParts(prompt, "exclude");
  expect(next.instruction).toContain("분석해 줘");
  expect(next.instruction).not.toContain("이전 원문");
});

test("a final colon inside a numbered quote is not another terminal title", () => {
  const source = { kind: "file" as const, path: "input.txt" };
  const prompt = instructionOf("확인", [quote(source, "이전 원문\n문장:", "내 의견")]);
  expect(plainInstruction(prompt)).toBe("확인\n내 의견");
  expect(instructionParts(prompt, "exclude").instruction).toBe("확인\n내 의견");
  expect(instructionParts(prompt, "include").instruction).toBe("확인\n내 의견");
});

test("a terminal source ending in a colon keeps the instruction after its closing fence", () => {
  const text = terminalText({ kind: "file", path: "x.py" }, "def f():") + "내 의견";
  expect(instructionParts(text, "exclude").instruction).toBe("내 의견");
  const second = terminalText({ kind: "file", path: "y.py" }, "def g():");
  expect(instructionParts(text + "\n" + second + "다음 의견", "exclude").instruction).toBe("내 의견\n다음 의견");
});

test.each([false, true])(
  "comments and later plain code survive two terminal excerpts, truncated example %s",
  (partial) => {
    const intro = partial ? "분석\n예시:\n```\n초안\n\n" : "분석\n";
    const one = terminalText({ kind: "file", path: "x.py" }, "이전 첫 원문\ndef f():");
    const two = terminalText({ kind: "file", path: "y.py" }, "이전 둘째 원문\ndef g():");
    for (const language of ["", "ts"]) {
      const tail = "끝 의견\n```" + language + "\n직접 쓴 코드\n```";
      const prompt = intro + one + "사이 의견\n" + two + tail;
      expect(instructionParts(prompt, "exclude").instruction).toBe("분석\n사이 의견\n" + tail);
    }
  },
);

test.each([
  ["x.py", "\n\n"],
  ["x.py", "\n"],
  ["LICENSE", "\n\n"],
] as const)("incomplete examples on both sides do not expose a terminal file %#", (path, gap) => {
  const source = terminalText({ kind: "file", path }, "이전 원문");
  const prompt = "분석\n예시:\n```\n초안" + gap + source + "끝 의견\n```\n미완성";
  const next = instructionParts(prompt, "exclude");
  expect(next.instruction).toContain("분석");
  expect(next.instruction).not.toContain("이전 원문");
});

test.each(["a = 1\n\ndef f():", "# check\nif self.ready:"])(
  "a complete terminal excerpt can end in code with a colon %#",
  (body) => {
    const src = { kind: "file" as const, path: "x.py" };
    const next = terminalText({ kind: "file", path: "y.py" }, "def g():");
    for (const file of [src, { ...src, from: 1, to: 3 }]) {
      expect(instructionParts(terminalText(file, body) + "내 의견", "exclude").instruction).toBe("내 의견");
      const text = terminalText(file, body) + "첫 의견\n" + next + "둘째 의견";
      expect(instructionParts(text, "exclude").instruction).toBe("첫 의견\n둘째 의견");
    }
  },
);

test("a pasted log keeps the user's instructions but does not become reusable prompt text", () => {
  const logs = [
    "[앞의 37줄을 뺐습니다]",
    "출처: web 실행",
    "> 2026-12-24 05:03:13 UTC stdout listening on 3000",
    "> 2026-12-24 05:03:14 UTC stderr token=[REDACTED]",
    "",
    "출처: 컨테이너 app-db-1",
    "> 2026-12-24 05:03:14+09:00 system ready",
    "> 2026-12-24 05:03:15 stdout",
  ].join("\n");
  const own = "출처: 내 문서\n> 직접 쓴 인용\n이 부분을 확인하세요.";
  for (const mode of [undefined, "exclude", "include"] as const) {
    const recovered = instructionParts("원인 확인\n" + logs + "\n\n" + own, mode);
    expect(recovered.instruction).toBe("원인 확인\n" + own);
    expect(recovered.attachments).toBe(true);
  }
  expect(plainInstruction(logs)).toBe("");
  const custom = "출처: 설명\n> 2026-12-24 25:03:14 UTC stdout 예시\n출처: 내 글\n> 2026-12-24 05:03:15 trace 의견";
  expect(plainInstruction(logs + "\n" + custom)).toBe(custom);
});

test("an unfinished numbered excerpt does not hide the start of a terminal attachment", () => {
  const source = { kind: "file" as const, path: "input.txt" };
  const numbered = instructionOf("확인", [quote(source, "앞 인용 일부")]);
  const prompt = numbered.slice(0, numbered.lastIndexOf("```")) + terminalText(source, "뒤 인용") + "내 의견";
  expect(instructionParts(prompt, "exclude").instruction).toBe("확인\n내 의견");
});

test("a later longer fence protects both the unfinished excerpt and text after a shorter fence", () => {
  const source = { kind: "file" as const, path: "input.txt" };
  const body = "이전 첫 줄\n```\n이전 끝 줄";
  const prefix = "분석해 줘\n예시:\n```\n앞 인용 일부\n\n";
  const numbered = instructionOf("", [quote(source, body, "내 의견")]);
  expect(instructionParts(prefix + numbered, "exclude").instruction).toBe("분석해 줘\n내 의견");
  const terminal = terminalText(source, body);
  expect(instructionParts(prefix + terminal + "추가 지시", "exclude").instruction).toBe("분석해 줘\n추가 지시");
  const stored = formatInstruction("", {
    kind: "new",
    sources: [{ kind: "log", target: "log", start: 1, end: 1, revision: "unknown", excerpt: body }],
  });
  expect(instructionParts(prefix + stored + "\n추가 지시", "exclude").instruction).toBe("분석해 줘\n추가 지시");
});

test("a completed nested reference cannot cut off the rest of a quoted source", () => {
  const source = { kind: "file" as const, path: "input.txt" };
  const body = referenceBlock(["원문"]) + "\n인용의 나머지\n[참고 1] 예시";
  expect(plainInstruction(instructionOf("확인", [quote(source, body, "내 의견")]))).toBe("확인\n내 의견");
});

test("quote-like headings and ordinary code in the user's own text and comments survive", () => {
  const text = "[인용 1] 내 제목\n본문\n\n[인용 2] 예시\n```ts\n코드\n```";
  const note = "제어 문자는 보이는 글자로 바꿔 적었습니다: ␛ ESC를 확인하세요\n[인용 3] 내 의견\n그대로";
  expect(plainInstruction(text)).toBe(text);
  expect(plainInstruction(instructionOf(text, [quote(diff("old", 1, 1), "생략", note)]))).toBe(text + "\n" + note);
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
