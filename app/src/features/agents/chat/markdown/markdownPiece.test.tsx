import { cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Markdown } from "./Markdown";

/** How many elements were given to React, drawn or not. */
const made = vi.hoisted(() => ({ count: 0 }));
vi.mock("react/jsx-dev-runtime", async (original) => {
  const real = await original<typeof import("react/jsx-dev-runtime")>();
  const jsxDEV: typeof real.jsxDEV = (...args) => {
    made.count++;
    return real.jsxDEV(...args);
  };
  return { ...real, jsxDEV };
});

beforeEach(() => {
  made.count = 0;
});
afterEach(cleanup);

it("a_piece_does_not_go_through_all_of_a_long_answer", () => {
  // Every block of code is a chunk of its own.
  const text = Array.from({ length: 1200 }, (_, i) => `문단 ${i}\n\n\`\`\`\nx = ${i};\n\`\`\`\n\n`).join("");
  const view = render(<Markdown text={text} open keep="1:text" />);
  const chunks = () => [...view.container.querySelectorAll("[data-chunk]")];
  const before = chunks();
  expect(before).toHaveLength(2400);
  made.count = 0;
  view.rerender(<Markdown text={`${text}다음 글`} open keep="1:text" />);
  const after = chunks();
  expect(after.at(-1)).toHaveTextContent("다음 글");
  // The others stayed, one beside the other.
  expect(after.length).toBe(2401);
  expect(before.every((chunk, index) => chunk === after[index])).toBe(true);
  expect(new Set(after.map((chunk) => chunk.parentElement)).size).toBe(1);
  expect(made.count).toBeLessThan(400);
});
