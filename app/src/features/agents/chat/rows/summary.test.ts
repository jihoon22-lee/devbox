import type { ChatFile, ChatItemBody } from "../../../../rpc/gen/rpc";
import { changed, commandLine, endText, firstLine, indented, runOf, startsOpen, tail, toolSubject } from "./summary";

const file = (diff: string, over: Partial<ChatFile> = {}): ChatFile => ({
  path: "a.ts",
  change: { type: "edit" },
  diff,
  leftOut: 0,
  ...over,
});
type Tool = Extract<ChatItemBody, { kind: "tool" }>;
const tool = (over: Partial<Tool> = {}): Tool => ({
  kind: "tool",
  name: "devbox_run_task",
  input: "{}",
  output: { text: '{"id":"r1","defId":"test"}', leftOut: 0 },
  status: "done",
  ...over,
});

test.each([
  ["one", undefined, "one"],
  ["one\n", undefined, "one"],
  ["\n\n  one\ntwo", undefined, "  one …"],
  ["abcdef", 3, "abc …"],
  // Not between the two halves of a character.
  ["ab😀cd", 3, "ab …"],
  ["", undefined, ""],
])("the first line of %j", (text, max, line) => {
  expect(firstLine(text, max)).toBe(line);
});

test.each([
  ["/bin/bash -lc 'touch a.txt'", "touch a.txt"],
  ["bash -c ls", "ls"],
  ['/usr/bin/zsh -lc "echo \\"hi\\" a\\\\b"', 'echo "hi" a\\b'],
  ["sh -c 'it'\\''s'", "it's"],
  ["bash -lc 'a\nb'", "a\nb"],
  // Taken apart wrongly it would show another command than the one that ran.
  ["bash -lc 'touch a.txt", "bash -lc 'touch a.txt"],
  ["bash -lc 'a' 'b'", "bash -lc 'a' 'b'"],
  ['bash -lc "echo $HOME"', 'bash -lc "echo $HOME"'],
  ['bash -lc "echo `id`"', 'bash -lc "echo `id`"'],
  ["bash -lc a; rm b", "bash -lc a; rm b"],
  ["bash -lc a\\u{202e}b", "bash -lc a\\u{202e}b"],
  ["bash -x a.sh", "bash -x a.sh"],
  ["my-bash -c 'ls'", "my-bash -c 'ls'"],
])("the command in %j", (command, inner) => {
  expect(commandLine(command)).toBe(inner);
});

test("toolSubject finds one thing the tool works on, as it is written", () => {
  expect(toolSubject('{"x":1,"path":"src/\\u202ea.ts"}')).toBe("src/\\u202ea.ts");
  expect(toolSubject('{"path":"/w/app","pattern":"foo"}')).toBe("foo");
  expect(toolSubject('{"a":{"file_path":"no"},"b":["x"],"note":"y","c":"z"}')).toBe("y");
  expect(toolSubject('{"command":"echo \\"a\\" \\\\ \\/ \\n"}')).toBe('echo "a" \\ / \\n');
  expect(toolSubject('{"file_path":"","query":"q"}')).toBe("q");
  expect(toolSubject('{"n":1}')).toBeUndefined();
  expect(toolSubject('["a"]')).toBeUndefined();
  expect(toolSubject("")).toBeUndefined();
  expect(toolSubject(" \n")).toBeUndefined();
});

test("an input that is no JSON is the subject itself", () => {
  // Codex gives a search, the prompt of a picture and that of another agent as they are.
  for (const text of ["rust", '"exact words" rust', "[rust] lifetimes", "{a} b", "rust \\u{202e}x"])
    expect(toolSubject(text)).toBe(text);
});

test("toolSubject believes nothing that stands after a cut", () => {
  expect(toolSubject('{"file_path":"/w/a.ts","content":"aaa\n…\nbbb"}')).toBe("/w/a.ts");
  expect(toolSubject('{"content":"aaa\n…\nbbb","file_path":"/w/a.ts"}')).toBe("aaa\n…\nbbb");
  expect(toolSubject('{"a":{"b":1\n…\n},"path":"p"}')).toBeUndefined();
});

test("indented puts space between, and changes no character", () => {
  expect(indented('{"n":12345678901234567890,"a":[1]}')).toBe(
    '{\n  "n": 12345678901234567890,\n  "a": [\n    1\n  ]\n}',
  );
  expect(indented('{ "a\\u202e": "x, {y}: \\"z\\"", "b": {}, "c": [ ] }')).toBe(
    '{\n  "a\\u202e": "x, {y}: \\"z\\"",\n  "b": {},\n  "c": []\n}',
  );
  for (const text of ["plain", '{"a":\n…\n1}', "{", ""]) expect(indented(text)).toBe(text);
});

test("indented does not grow without end", () => {
  const depth = 20_000;
  expect(indented("[".repeat(depth) + "]".repeat(depth)).length).toBeLessThan(depth * 200);
});

test("changed counts the lines, and says nothing when some were left out", () => {
  expect(changed([file("@@ -1 +1,2 @@\n-a\n+b\n+--c\n")])).toEqual({ added: 2, removed: 1 });
  expect(changed([file("-b\n-c\n+B\n+C\n+C2\n")])).toEqual({ added: 3, removed: 2 });
  expect(changed([file("+a"), file("-b")])).toEqual({ added: 1, removed: 1 });
  expect(changed([file("+a"), file("-b", { leftOut: 1 })])).toBeUndefined();
});

test("only a failed preparation and what a tool says to a command start open", () => {
  const output = { text: "", leftOut: 0 };
  expect(startsOpen({ kind: "preparation", output, status: "failed" })).toBe(true);
  expect(startsOpen({ kind: "preparation", output, status: "done" })).toBe(false);
  expect(startsOpen(tool({ name: "/context" }))).toBe(true);
  expect(startsOpen(tool({ status: "failed" }))).toBe(false);
  expect(startsOpen({ kind: "command", command: "ls", output, status: "failed" })).toBe(false);
  expect(startsOpen({ kind: "plan", text: "1" })).toBe(false);
});

test("runOf knows the run that devbox_run_task started", () => {
  expect(runOf(tool())).toBe("r1");
  expect(runOf(tool({ name: "mcp__devbox__devbox_run_task" }))).toBe("r1");
  expect(runOf(tool({ name: "devbox_logs" }))).toBeUndefined();
  for (const status of ["running", "failed", "refused", "stopped"] as const)
    expect(runOf(tool({ status }))).toBeUndefined();
  for (const text of ["not JSON", "", "null", "[]", '{"id":1}', '{"id":""}', '{"defId":"t"}'])
    expect(runOf(tool({ output: { text, leftOut: 0 } }))).toBeUndefined();
});

test("tail is the end of a text: 40 lines, and no more than 8,000 characters", () => {
  const lines = (count: number) => Array.from({ length: count }, (_, index) => `${index + 1}`).join("\n");
  expect(tail(lines(40))).toEqual({ shown: lines(40), lines: 40, cut: false });
  expect(tail(`${lines(40)}\n`)).toEqual({ shown: `${lines(40)}\n`, lines: 40, cut: false });
  const over = tail(lines(41));
  expect(over).toMatchObject({ lines: 41, cut: true });
  expect(over.shown.split("\n")).toHaveLength(40);
  expect(over.shown.startsWith("2\n")).toBe(true);
  expect(tail("x".repeat(64 * 1024))).toEqual({ shown: "x".repeat(8000), lines: 1, cut: true });
  const halves = tail(`x${"😀".repeat(4000)}y`);
  expect(halves.shown).toBe(`${"😀".repeat(3999)}y`);
  expect(tail("")).toEqual({ shown: "", lines: 0, cut: false });
});

test("what is said of the end of an output counts the lines that are not all there", () => {
  const said = (text: string) => endText(text, tail(text));
  const lines = (count: number) => Array.from({ length: count }, (_, at) => String(at + 1)).join("\n");
  expect(said(lines(100))).toBe("마지막 40줄만 보입니다 · 나머지 60줄");
  expect(said(`${lines(1100)}\n`)).toBe("마지막 40줄만 보입니다 · 나머지 1,060줄");
  // Of the first line that is shown only its end is there.
  expect(said(`1\n${"x".repeat(9000)}\n3\n4`)).toBe("마지막 2줄만 보입니다 · 나머지 2줄");
  // Exactly from the start of a line on.
  expect(said(`1\n${"x".repeat(7998)}\n3`)).toBe("마지막 2줄만 보입니다 · 나머지 1줄");
  expect(said("x".repeat(9000))).toBe("마지막 줄의 끝만 보입니다");
  expect(said(`1\n2\n${"x".repeat(9000)}`)).toBe("마지막 줄의 끝만 보입니다 · 나머지 2줄");
});
