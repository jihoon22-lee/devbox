import { cleanup, render, screen } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, expect, test, vi } from "vitest";
import type { RpcClient } from "../../rpc/client";
import type { LogLine, LogSource } from "../../rpc/gen/rpc";
import { LogBody, shownNoteText as shownText } from "./LogBody";
import type { LogRow } from "./logState";
import { pickedLog, sourceNames } from "./noteLog";

const A: LogSource = { kind: "run", runId: "a1" };
const B: LogSource = { kind: "file", path: "/var/log/app.log" };
const line = (text: string, src: LogSource = A): LogLine => ({
  src,
  ts: "2026-12-24T05:03:13.250Z",
  stream: "stderr",
  text,
});
const STAMP = "2026-12-24 05:03:13 UTC stderr";
const GAP = "탭이 숨어 있던 동안의 줄은 빠졌습니다";

/** The rows as the log list draws them, with a text before and behind the list. */
function show(rows: LogRow[]) {
  render(
    createElement(
      "main",
      null,
      createElement("p", null, "로그 앞"),
      createElement(
        "div",
        { role: "log" },
        rows.map((row, index) =>
          createElement(
            "div",
            { key: index },
            "gap" in row ? GAP : createElement(LogBody, { line: row, onOpenLocation: () => {} }),
          ),
        ),
      ),
      createElement("p", null, "로그 뒤"),
    ),
  );
  const list = screen.getByRole("log");
  return { list, pick: () => pickedLog(list, rows) };
}
/** The text node that begins with `text`, in the row `index` of the list when one is given. */
function textAt(text: string, index?: number): Text {
  const root = index === undefined ? document.body : screen.getByRole("log").children[index]!;
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) if (walker.currentNode.textContent?.startsWith(text)) return walker.currentNode as Text;
  throw new Error(`no text ${text}`);
}
function select(from: Node, start: number, to: Node, end: number) {
  const range = document.createRange();
  range.setStart(from, start);
  range.setEnd(to, end);
  window.getSelection()?.removeAllRanges();
  window.getSelection()?.addRange(range);
}
afterEach(() => {
  window.getSelection()?.removeAllRanges();
  cleanup();
  vi.useRealTimers();
});

test("a part of one line is that part and nothing else", () => {
  const { pick } = show([line("ERROR disk full"), line("ERROR two")]);
  const text = textAt("ERROR disk");
  select(text, 6, text, 10);
  expect(pick()).toEqual({ text: "disk", sources: [A] });
});

test("a line picked with its time and stream has blanks between the columns", () => {
  const { pick } = show([line("ERROR two")]);
  select(textAt("2026-12-24"), 0, textAt("ERROR two"), 5);
  expect(pick()?.text).toBe(`${STAMP} ERROR`);
});

test("two lines are two whole lines, with their full time and stream", () => {
  const { pick } = show([line("ERROR one"), line("ERROR two"), line("three")]);
  select(textAt("ERROR one"), 6, textAt("ERROR two"), 2);
  expect(pick()).toEqual({ text: `${STAMP} ERROR one\n${STAMP} ERROR two`, sources: [A] });
});

test("colour codes stay out of two lines", () => {
  const { pick } = show([line("\x1b[31mERROR\x1b[0m one"), line("\x1b[1;32mok\x1b[0m two")]);
  select(textAt("ERROR"), 1, textAt("ok"), 1);
  expect(pick()?.text).toBe(`${STAMP} ERROR one\n${STAMP} ok two`);
});

test("an end before the first letter of a line does not count that line", () => {
  const { list, pick } = show([line("ERROR one"), line("ERROR two")]);
  for (const [node, offset] of [
    [textAt("2026-12-24", 1), 0],
    [list.children[1]!.firstElementChild!, 0],
    [list.children[1]!, 0],
    [list, 1],
  ] as const) {
    select(textAt("ERROR one"), 0, node, offset);
    expect(pick()?.text).toBe("ERROR one");
  }
});

test("an end right behind the last line is the end of that line", () => {
  const { list, pick } = show([line("ERROR one"), line("ERROR two")]);
  for (const [node, offset] of [
    [list, 2],
    [textAt("로그 뒤"), 0],
    [textAt("로그 뒤").parentElement!, 0],
  ] as const) {
    select(textAt("ERROR two"), 0, node, offset);
    expect(pick()?.text).toBe("ERROR two");
  }
});

test("lines of several sources name each source once, in their order", () => {
  const { pick } = show([line("one", B), line("two"), line("three", B)]);
  select(textAt("one"), 0, textAt("three"), 5);
  expect(pick()).toEqual({ text: `${STAMP} one\n${STAMP} two\n${STAMP} three`, sources: [B, A] });
});

test("the row that says lines are missing is left out", () => {
  const { pick } = show([line("one"), { gap: true }, line("two")]);
  select(textAt("one"), 0, textAt("two"), 3);
  expect(pick()?.text).toBe(`${STAMP} one\n${STAMP} two`);
});

test("the button of a file position is a part of the text", () => {
  const { pick } = show([line("at src/main.rs:12:5 failed"), line("two")]);
  select(textAt("at "), 0, textAt(" failed"), 7);
  expect(pick()?.text).toBe("at src/main.rs:12:5 failed");
  select(textAt("src/main.rs"), 4, textAt("two"), 1);
  expect(pick()?.text).toBe(`${STAMP} at src/main.rs:12:5 failed\n${STAMP} two`);
});

test("a line cut at the display limit goes as far as it is seen, and says so", () => {
  const long = line("가".repeat(32_770));
  const { pick } = show([long, line("two")]);
  select(textAt("가"), 0, textAt("two"), 1);
  expect(pick()?.text).toBe(`${STAMP} ${"가".repeat(32_768)} … (표시 길이 제한)\n${STAMP} two`);
});

test("a selection that begins or ends in another text is none of the log", () => {
  const { pick } = show([line("one"), line("two")]);
  select(textAt("로그 앞"), 0, textAt("two"), 3);
  expect(pick()).toBeNull();
  select(textAt("one"), 0, textAt("로그 뒤"), 2);
  expect(pick()).toBeNull();
  select(textAt("one"), 1, textAt("one"), 1);
  expect(pick()).toBeNull();
  window.getSelection()?.removeAllRanges();
  expect(pick()).toBeNull();
});

test("shownText is the text the line is drawn with", () => {
  const texts = [
    "\x1b[31mERROR\x1b[0m at src/a.ts:3\tend",
    "clipped by the daemon [log line truncated]",
    // The display limit falls between the two halves of the last character.
    `${"a".repeat(32_767)}🙂 rest`,
    "",
  ];
  for (const text of texts) {
    const { container, unmount } = render(createElement(LogBody, { line: line(text) }));
    expect(shownText(line(text))).toBe(container.firstElementChild!.lastElementChild!.textContent);
    expect(shownText(line(text))).not.toMatch(/\p{Surrogate}/u);
    unmount();
  }
  expect(shownText(line(texts[1]!))).toBe(texts[1]);
  expect(shownText(line(texts[2]!))).toBe(`${"a".repeat(32_767)}\uFFFD … (표시 길이 제한)`);
});

const client = (call: (method: string, params: Record<string, unknown>) => unknown) =>
  ({ call: vi.fn(async (method: string, params: never) => call(method, params)) }) as unknown as RpcClient;
const container = (id: string): LogSource => ({ kind: "container", id });

test("sources go by the name of the task, the container and the file", async () => {
  const daemon = client((method) =>
    method === "runtime.get" ? { run: { defId: "test" } } : { items: [{ id: "c0ffee0123456789", name: "db" }] },
  );
  const sources = [A, container("c0ffee0123456789"), container("beef000000001111"), { ...B, path: "/a\nb" }];
  expect(await sourceNames(daemon, sources)).toEqual([
    { kind: "run", id: "a1", label: "test 실행" },
    { kind: "log", label: "컨테이너 db" },
    { kind: "log", label: "컨테이너 beef0000" },
    { kind: "log", label: "/a\uFFFDb" },
  ]);
  // Two containers, one question.
  expect(daemon.call).toHaveBeenCalledTimes(2);
});

test("an unknown run and a daemon that does not answer leave the ID as the name", async () => {
  const id = "0123456789abcdef0123456789abcdef";
  const run: LogSource = { kind: "run", runId: id };
  const failing = client(() => {
    throw new Error("not found");
  });
  expect(await sourceNames(failing, [run])).toEqual([{ kind: "run", id, label: "실행 01234567" }]);
  vi.useFakeTimers();
  const silent = client(() => new Promise(() => {}));
  const names = sourceNames(silent, [run, container("c0ffee0123456789")]);
  await vi.advanceTimersByTimeAsync(2000);
  expect(await names).toEqual([
    { kind: "run", id, label: "실행 01234567" },
    { kind: "log", label: "컨테이너 c0ffee01" },
  ]);
});

test("eight sources are all named, and of ten the last three are counted", async () => {
  const files = (count: number): LogSource[] =>
    Array.from({ length: count }, (_, index) => ({ kind: "file", path: `/log/${index}` }));
  const none = client(() => {});
  expect((await sourceNames(none, files(8))).map((source) => source.label)).toEqual(
    files(8).map((_, i) => `/log/${i}`),
  );
  const ten = await sourceNames(none, files(10));
  expect(ten).toHaveLength(8);
  expect(ten.at(-1)).toEqual({ kind: "log", label: "외 3곳" });
});
