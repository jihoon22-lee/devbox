import type { ChatField, ChatItemBody } from "../../../rpc/gen/rpc";
import { rowText, selectedText, shownText } from "./copy";
import { row } from "./testing";

const output = (text: string) => ({ text, leftOut: 0 });
const field = (name: string, label = ""): ChatField => ({
  name,
  label,
  kind: "text",
  options: [],
  preset: [],
  required: true,
  other: false,
  secret: false,
});
const edit = { path: "src/a.ts", change: { type: "edit" }, diff: "@@ -1 +1 @@\n-x\n+y\n", leftOut: 0 } as const;
const move = { path: "b.ts", change: { type: "move", to: "c.ts" }, diff: "", leftOut: 0 } as const;

const table: [string, ChatItemBody, folded: string, whole: string][] = [
  ["user", { kind: "user", text: "고쳐 줘\n지금" }, "고쳐 줘\n지금", "고쳐 줘\n지금"],
  [
    "answer with repeated list markers",
    { kind: "answer", text: "7) 하나\n1) 둘", questions: [] },
    "7) 하나\n1) 둘",
    "7) 하나\n1) 둘",
  ],
  [
    "answer",
    { kind: "answer", text: "**어느** 쪽?", questions: [field("side", "방향"), field("why")] },
    "**어느** 쪽?",
    "**어느** 쪽?\n방향\nwhy",
  ],
  ["plan", { kind: "plan", text: "1. 읽기\n2. 고치기" }, "1. 읽기\n2. 고치기", "1. 읽기\n2. 고치기"],
  ["thinking", { kind: "thinking", text: "먼저 읽는다" }, "생각", "먼저 읽는다"],
  [
    "command",
    { kind: "command", command: "/bin/bash -lc 'ls -a'", output: output("a\nb\n"), exitCode: 1, status: "failed" },
    "$ ls -a",
    "$ ls -a\na\nb\n",
  ],
  [
    "command of several lines",
    { kind: "command", command: "cat <<X\none\nX", output: output(""), status: "done" },
    "$ cat <<X …",
    "$ cat <<X\none\nX",
  ],
  [
    "tool",
    { kind: "tool", server: "fs", name: "read", input: '{"path":"a"}', output: output("글"), status: "done" },
    "fs · read",
    'fs · read\n{\n  "path": "a"\n}\n글',
  ],
  [
    "tool without a server",
    { kind: "tool", name: "webSearch", input: "", output: output("글"), status: "done" },
    "웹 검색",
    "웹 검색\n글",
  ],
  [
    "files",
    { kind: "files", files: [edit, move], more: 2, status: "done" },
    "수정 src/a.ts\n이동 → c.ts b.ts\n외 2개",
    "수정 src/a.ts\n@@ -1 +1 @@\n-x\n+y\n이동 → c.ts b.ts\n외 2개",
  ],
  [
    "request of a permission",
    {
      kind: "request",
      id: "q",
      ask: {
        type: "permission",
        action: "command",
        subject: "rm -rf build",
        folder: "/w",
        reason: "정리",
        files: [edit],
      },
      answers: [],
      complete: true,
      state: { type: "answered", answer: { type: "choice", choice: "refuse" } },
    },
    "명령을 실행하려고 합니다\nrm -rf build\n폴더: /w\n거절함",
    "명령을 실행하려고 합니다\nrm -rf build\n수정 src/a.ts\n@@ -1 +1 @@\n-x\n+y\n폴더: /w\n정리\n거절함",
  ],
  [
    "request answered with a button of the tool",
    {
      kind: "request",
      id: "q",
      ask: { type: "permission", action: "command", subject: "ls", files: [] },
      answers: ["refuse"],
      options: [{ value: "0", label: "거절", refuses: false }],
      complete: true,
      state: { type: "answered", answer: { type: "fields", fields: [{ name: "option", values: ["0"] }] } },
    },
    "명령을 실행하려고 합니다\nls\n도구의 단추로 답함: 거절 (거절이라고 밝히지 않은 답)",
    "명령을 실행하려고 합니다\nls\n도구의 단추로 답함: 거절 (거절이라고 밝히지 않은 답)",
  ],
  [
    "request of an answer",
    {
      kind: "request",
      id: "q",
      ask: { type: "question", asker: "fs", text: "어디?", fields: [field("where", "자리")] },
      answers: [],
      complete: true,
      state: { type: "open" },
    },
    "질문에 답해 주세요\nfs의 질문\n어디?\n답을 기다립니다",
    "질문에 답해 주세요\nfs의 질문\n어디?\n자리\n답을 기다립니다",
  ],
  ["compaction", { kind: "compaction", status: "done" }, "문맥을 압축했습니다", "문맥을 압축했습니다"],
  ["hidden", { kind: "hidden", name: "x" }, "표시하지 않는 항목: x", "표시하지 않는 항목: x"],
  [
    "notice",
    { kind: "notice", level: "warning", code: "turnFailed", text: "한도" },
    "답변을 끝내지 못했습니다: 한도",
    "답변을 끝내지 못했습니다: 한도",
  ],
  [
    "preparation",
    { kind: "preparation", output: output("no"), exitCode: 1, status: "failed" },
    "준비 명령",
    "준비 명령\nno",
  ],
];
test.each(table)("the text of a row: %s", (_name, body, folded, whole) => {
  expect(rowText(body, false)).toBe(folded);
  expect(rowText(body, true)).toBe(whole);
});

const cutOutput = { text: "앞\n…\n뒤", leftOut: 2048 };
const emptied = { ...edit, diff: "", leftOut: 120_000 };
const cutRequest = (ask: Extract<ChatItemBody, { kind: "request" }>["ask"]): ChatItemBody => ({
  kind: "request",
  id: "q",
  ask,
  answers: [],
  complete: false,
  state: { type: "open" },
});
const incomplete: [string, ChatItemBody, whole: string][] = [
  [
    "command",
    { kind: "command", command: "ls", output: cutOutput, status: "done" },
    "$ ls\n2KB를 줄였습니다\n앞\n…\n뒤",
  ],
  ["tool", { kind: "tool", name: "x", input: "", output: cutOutput, status: "done" }, "x\n2KB를 줄였습니다\n앞\n…\n뒤"],
  ["preparation", { kind: "preparation", output: cutOutput, status: "done" }, "준비 명령\n2KB를 줄였습니다\n앞\n…\n뒤"],
  [
    "a change of which nothing is left",
    { kind: "files", files: [emptied, move], more: 0, status: "done" },
    "수정 src/a.ts\n118KB를 줄였습니다\n이동 → c.ts b.ts",
  ],
  [
    "request of a permission",
    cutRequest({ type: "permission", action: "files", subject: "src/a.ts", files: [emptied] }),
    "파일을 바꾸려고 합니다\nsrc/a.ts\n수정 src/a.ts\n118KB를 줄였습니다\n답을 기다립니다\n내용을 모두 보일 수 없어 거절만 할 수 있습니다.",
  ],
  [
    "request of an answer",
    cutRequest({ type: "question", text: "어디?", fields: [] }),
    "질문에 답해 주세요\n어디?\n답을 기다립니다\n내용을 모두 보일 수 없어 거절만 할 수 있습니다.",
  ],
];
test.each(incomplete)("a text that is not all there says so, as the screen does: %s", (_name, body, whole) => {
  expect(rowText(body, true)).toBe(whole);
});

const none = new Map<string, unknown>();
type Request = Extract<ChatItemBody, { kind: "request" }>;
const asked = (over: Partial<Request> = {}): Request => ({
  kind: "request",
  id: "q",
  ask: { type: "permission", action: "tool", subject: "1. 읽기", files: [] },
  answers: [],
  complete: true,
  state: { type: "open" },
  ...over,
});

test.each<[string, Request["state"]]>([
  ["거절함", { type: "answered", answer: { type: "choice", choice: "refuse" } }],
  ["답을 보내는 중…", { type: "answering", answer: { type: "choice", choice: "refuse" } }],
  ["답하지 않고 끝난 요청입니다", { type: "gone" }],
])("a request that is not open any more has no word of what can be done: %s", (words, state) => {
  expect(rowText(asked({ complete: false, state }), true)).toBe(`도구를 쓰려고 합니다\n1. 읽기\n${words}`);
});

test("an open request of which the card cannot show all says so, also when the daemon calls it complete", () => {
  const ask = { type: "permission", action: "files", subject: "", files: [{ ...edit, diff: "" }] } as const;
  expect(rowText(asked({ ask: { ...ask, files: [...ask.files] } }), true)).toBe(
    "파일을 바꾸려고 합니다\n수정 src/a.ts\n답을 기다립니다\n내용을 모두 보일 수 없어 거절만 할 수 있습니다.",
  );
});

test("a request has the title of its card, which the plan before it can give", () => {
  const plan: ChatItemBody = { kind: "plan", text: "1. 읽기" };
  const whole = "계획대로 시작하려고 합니다\n1. 읽기\n답을 기다립니다";
  expect(rowText(asked(), true, plan)).toBe(whole);
  expect(shownText(row(3, asked()), none, plan)).toBe(whole);
  expect(rowText(asked(), true, { ...plan, text: "2. 고치기" })).toBe("도구를 쓰려고 합니다\n1. 읽기\n답을 기다립니다");
});

const command: ChatItemBody = { kind: "command", command: "ls", output: output("출력"), status: "done" };

test("a row that is not drawn has its output only while it is unfolded", () => {
  expect(shownText(row(3, command), none)).toBe("$ ls");
  expect(shownText(row(3, command), new Map([["3:command", true]]))).toBe("$ ls\n출력");
  expect(shownText(row(3, command), new Map([["4:command", true]]))).toBe("$ ls");
});

test("a row that nobody pressed is as it starts, and what cannot be folded is whole", () => {
  const failed: ChatItemBody = { kind: "preparation", output: output("no"), exitCode: 1, status: "failed" };
  expect(shownText(row(1, failed), none)).toBe("준비 명령\nno");
  expect(shownText(row(1, failed), new Map([["1:preparation", false]]))).toBe("준비 명령");
  expect(shownText(row(1, { kind: "answer", text: "답", questions: [field("side")] }), none)).toBe("답\nside");
});

test("a row that takes no room on the screen has no text", () => {
  expect(shownText(row(1, { kind: "thinking", text: " " }), none)).toBe("");
  expect(shownText(row(1, { kind: "thinking", text: "글" }), none)).toBe("생각");
});

/** The drawn rows of a list: each has its text, and a button beside it. */
function drawn(...rows: [position: number, text: string][]) {
  document.body.innerHTML = `<header>머리</header><div id="list">${rows
    .map(
      ([at, text]) =>
        `<div data-row="${at}"><p>옆</p><div data-row-text><b>${text}</b></div><button>복사</button></div>`,
    )
    .join("")}</div><footer>아래</footer>`;
  const list = document.getElementById("list")!;
  const text = (at: number) => list.querySelector(`[data-row="${at}"] b`)!.firstChild!;
  const select = (from: Node, start: number, to: Node, end: number) => {
    const selection = getSelection()!;
    selection.setBaseAndExtent(from, start, to, end);
    return selection;
  };
  return { list, text, select };
}
const stored = (position: number): string | undefined => `저장된 ${position}`;
const ends = ({ anchorNode, anchorOffset, focusNode, focusOffset }: Selection) => [
  anchorNode,
  anchorOffset,
  focusNode,
  focusOffset,
];

test("the two end rows give what was selected and those between them all that is stored", () => {
  const { list, text, select } = drawn([3, "가나다"], [7, "라마바"]);
  const selection = select(text(3), 1, text(7), 2);
  expect(selectedText(list, selection, stored)).toBe("나다\n\n저장된 4\n\n저장된 5\n\n저장된 6\n\n라마");
});

test("a selection made upwards gives the same text and stays as it was", () => {
  const { list, text, select } = drawn([3, "가나다"], [4, "중간"], [5, "라마바"]);
  const selection = select(text(5), 2, text(3), 1);
  const before = ends(selection);
  expect(selectedText(list, selection, stored)).toBe("나다\n\n저장된 4\n\n라마");
  expect(ends(selection)).toEqual(before);
});

test("the selection is put back also when a text cannot be made", () => {
  const { list, text, select } = drawn([3, "가나다"], [5, "라마바"]);
  const selection = select(text(5), 2, text(3), 1);
  const before = ends(selection);
  const broken = () => {
    throw new Error("broken");
  };
  expect(() => selectedText(list, selection, broken)).toThrow("broken");
  // A row between them that is not there: what is left must not pass for all of it.
  expect(() => selectedText(list, selection, () => undefined)).toThrow();
  expect(ends(selection)).toEqual(before);
});

test("rows are one blank line apart, whatever their texts begin and end with", () => {
  const { list, text, select } = drawn([1, "가"], [4, "나"]);
  const texts = ["\n\n둘\n\n\n", ""];
  expect(selectedText(list, select(text(1), 0, text(4), 1), (at) => texts[at - 2])).toBe("가\n\n둘\n\n나");
});

test("of an end row only its text counts, not what stands beside it", () => {
  const { list, text, select } = drawn([1, "가"], [2, "나"]);
  const [first, second] = list.querySelectorAll("[data-row]");
  // From behind the text of the first row, and up to before the one of the second.
  const button = first!.querySelector("button")!.firstChild!;
  expect(selectedText(list, select(button, 0, text(2), 1), stored)).toBe("나");
  expect(selectedText(list, select(text(1), 0, second!.querySelector("p")!.firstChild!, 1), stored)).toBe("가");
});

test("a selection inside one row, or from outside of the list, is the browser's", () => {
  const { list, text, select } = drawn([1, "가나다"], [2, "라"]);
  const [head, foot] = ["header", "footer"].map((name) => document.querySelector(name)!.firstChild!);
  expect(selectedText(list, select(text(1), 0, text(1), 2), stored)).toBeUndefined();
  expect(selectedText(list, select(head!, 0, text(2), 1), stored)).toBeUndefined();
  expect(selectedText(list, select(foot!, 1, text(1), 1), stored)).toBeUndefined();
  expect(selectedText(list, select(head!, 0, foot!, 1), stored)).toBeUndefined();
  getSelection()!.removeAllRanges();
  expect(selectedText(list, getSelection()!, stored)).toBeUndefined();
});
