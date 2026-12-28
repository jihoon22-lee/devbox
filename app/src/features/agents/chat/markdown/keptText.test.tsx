import { setFlagsFromString } from "node:v8";
import { runInNewContext } from "node:vm";
import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { CodeBlock } from "./CodeBlock";
import { type Reading, read } from "./read";

const limit = Object.getOwnPropertyDescriptor(Error, "stackTraceLimit")!;
afterEach(() => {
  cleanup();
  Object.defineProperty(Error, "stackTraceLimit", limit);
});

setFlagsFromString("--expose-gc");
const collect = runInNewContext("gc") as () => void;
/** Bytes of what is still in use. */
const kept = () => {
  collect();
  return process.memoryUsage().heapUsed;
};

it("a_finished_block_does_not_keep_the_answer_as_it_was_then", () => {
  let text = "가".repeat(200_000);
  let reading: Reading = read(text, true);
  const before = kept();
  // Each of these pieces ends blocks: with the text of that time they would hold 160 MB.
  for (let n = 0; n < 400; n++) {
    text += `\n\n문단 ${n}의 글입니다.\n\n\`\`\`\nlet number = ${n};\n\`\`\`\n`;
    reading = read(text, true, reading);
  }
  expect((kept() - before) / 1e6).toBeLessThan(20);
  expect(reading.blocks.length).toBeGreaterThan(800);
});

it("a_group_of_lines_does_not_keep_the_code_as_it_was_then", () => {
  // The development build of React keeps the stack at which each element was made, with all that was in sight there.
  // It sets the limit itself: without a number there is no stack.
  Object.defineProperty(Error, "stackTraceLimit", { configurable: true, get: () => undefined, set: () => {} });
  const lines = `${"가".repeat(60)}\n`.repeat(50);
  let code = lines.repeat(60);
  const block = () => <CodeBlock info="" code={code} open keep="1:code" />;
  const view = render(block());
  const before = kept();
  // Each of these pieces ends a group: with the code of that time they would hold 120 MB.
  for (let n = 0; n < 150; n++) {
    code += lines;
    view.rerender(block());
  }
  expect((kept() - before) / 1e6).toBeLessThan(20);
  expect(view.container.querySelector("pre")!.childElementCount).toBe(211);
});

it("a streaming list retains only the final 12,000 lines", () => {
  // 40 rows per update, 69 UTF-8 bytes each. One persistent list, with no intervening blank lines.
  const before = kept();
  let reading = read("", true);
  for (let n = 0; n < 300; n++) {
    const line = `- ${String(n).padStart(4, "0")} ${"항목의본문".repeat(3)}${"x".repeat(16)}\n`;
    reading = read(reading.text + line.repeat(40), true, reading);
  }
  const bytes = kept() - before;
  expect(new TextEncoder().encode(reading.text).length).toBe(828_000);
  expect(reading.blocks).toHaveLength(300);
  expect(bytes).toBeLessThan(30_000_000);
});
