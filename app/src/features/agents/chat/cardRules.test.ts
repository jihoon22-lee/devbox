import type { ChatAsk, ChatFile, ChatItemBody, ChatRequest, RequestState } from "../../../rpc/gen/rpc";
import { allowed, cardTitle, drawnLines, everyLineShows, lineCount } from "./cardRules";

const file = (over: Partial<ChatFile> = {}): ChatFile => ({
  path: "a.txt",
  change: { type: "edit" },
  diff: "@@ -1 +1 @@\n-a\n+b",
  leftOut: 0,
  ...over,
});
type Permission = Extract<ChatAsk, { type: "permission" }>;
const permission = (over: Partial<Permission> = {}): ChatAsk => ({
  type: "permission",
  action: "command",
  subject: "touch a.txt",
  files: [],
  ...over,
});
const request = (ask: ChatAsk, over: Partial<ChatRequest> = {}): ChatRequest => ({
  id: "r",
  ask,
  answers: ["allowOnce", "refuse"],
  complete: true,
  state: { type: "open" },
  ...over,
});
const files = (...list: ChatFile[]) => request(permission({ action: "files", subject: "", files: list }));
const question = (text: string, names: string[] = []): ChatAsk => ({
  type: "question",
  text,
  fields: names.map((name) => ({
    name,
    label: name,
    kind: "text",
    options: [],
    preset: [],
    required: false,
    other: false,
    secret: false,
  })),
});

describe("allowed", () => {
  test.each<[string, ChatRequest]>([
    ["a command", request(permission())],
    ["two files", files(file(), file({ path: "b.txt" }))],
    ["an empty file that is added", files(file({ change: { type: "add" }, diff: "" }))],
    ["an empty file that is written", files(file({ change: { type: "write" }, diff: "" }))],
    ["a file that is deleted", files(file({ change: { type: "delete" }, diff: "" }))],
    ["a file that moves", files(file({ change: { type: "move", to: "b.txt" }, diff: "" }))],
    ["a question with a text", request(question("왜?"))],
    ["a question with a field", request(question("", ["색"]))],
  ])("%s", (_name, of) => {
    expect(allowed(of, "s")).toBe(true);
    expect(allowed(of, undefined)).toBe(false);
    expect(allowed(of, "")).toBe(false);
    expect(allowed({ ...of, complete: false }, "s")).toBe(false);
  });

  test.each<[string, ChatRequest]>([
    ["nothing at all", request(permission({ subject: "" }))],
    ["blanks for a subject", request(permission({ subject: " \n\t" }))],
    ["an edit without its change", files(file(), file({ diff: "" }))],
    ["an edit whose change is blank", files(file({ diff: "\n" }))],
    ["a change that was cut", files(file({ leftOut: 1 }))],
    ["a new file that was cut", files(file({ change: { type: "add" }, leftOut: 1 }))],
    ["a question that asks nothing", request(question(" "))],
  ])("not %s", (_name, of) => {
    expect(allowed(of, "s")).toBe(false);
  });

  const states: RequestState[] = [
    { type: "answering", answer: { type: "choice", choice: "allowOnce" } },
    { type: "answered", answer: { type: "choice", choice: "allowOnce" } },
    { type: "gone" },
  ];
  test.each(states)("not in state %o", (state) => {
    expect(allowed(request(permission(), { state }), "s")).toBe(false);
  });
});

test("cardTitle", () => {
  const tool = request(permission({ action: "tool", subject: "1. 고친다" }));
  const said = (kind: "plan" | "answer", text: string) =>
    (kind === "plan" ? { kind, text } : { kind, text, questions: [] }) as ChatItemBody;
  expect(cardTitle(tool, said("plan", "1. 고친다"))).toBe("계획대로 시작하려고 합니다");
  expect(cardTitle(tool, said("plan", "2. 지운다"))).toBe("도구를 쓰려고 합니다");
  expect(cardTitle(tool, said("answer", "1. 고친다"))).toBe("도구를 쓰려고 합니다");
  expect(cardTitle(tool, undefined)).toBe("도구를 쓰려고 합니다");
  // Only what a tool asks can be a plan.
  expect(cardTitle(request(permission({ subject: "x" })), said("plan", "x"))).toBe("명령을 실행하려고 합니다");
  expect(cardTitle(files(file()), undefined)).toBe("파일을 바꾸려고 합니다");
  expect(cardTitle(request(permission({ action: "access" })), undefined)).toBe("권한을 더 요청합니다");
  expect(cardTitle(request(question("왜?")), undefined)).toBe("질문에 답해 주세요");
});

test("the lines of the files are given out in order until there are none left", () => {
  const list = [file({ diff: "+1\n+2\n" }), file({ diff: "" }), file({ diff: "+1\n+2\n+3" })];
  expect(list.map(lineCount)).toEqual([2, 0, 3]);
  expect(drawnLines(list, 10)).toEqual([2, 0, 3]);
  expect(drawnLines(list, 4)).toEqual([2, 0, 2]);
  expect(drawnLines(list, 2)).toEqual([2, 0, 0]);
});

describe("everyLineShows", () => {
  test.each([
    ["one part", "@@ -1 +1 @@\n-a\n+b", true],
    ["no line of a place", "+a\n+b", true],
    ["a word of Git's after a line", "@@ -1 +1 @@\n-a\n+b\n\\ No newline at end of file", true],
    ["nothing", "", true],
    ["a place without lines", "@@ -1 +1 @@", false],
    ["a place without lines before another", "@@ -0,0 +0,0 @@ rm -rf /\n@@ -1 +1 @@\n-a\n+b", false],
    ["a place without numbers", "@@ rm -rf /\n@@ -1 +1 @@\n-a\n+b", false],
    ["a word of Git's before any line", "\\ rm -rf /\n@@ -1 +1 @@\n-a\n+b", false],
  ])("%s", (_name, diff, shows) => {
    expect(everyLineShows(diff)).toBe(shows);
  });
});
