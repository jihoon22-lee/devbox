import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { OpenedContext } from "../opened";
import { ReadingPlace } from "./deferredParts";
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
  expect(made.count).toBeLessThan(400);
});

it("the_browser_goes_through_few_boxes_of_a_long_answer", () => {
  const text = Array.from({ length: 1200 }, (_, i) => `문단 ${i}\n\n\`\`\`\nx = ${i};\n\`\`\`\n\n`).join("");
  const view = render(<Markdown text={text} open keep="1:text" />);
  const markdown = view.container.firstElementChild!;
  // Each of them is left out as a whole while it is not on screen. The last one still takes chunks.
  const parts = () => [...markdown.children];
  expect(parts()).toHaveLength(48);
  expect(parts().map((part) => part.childElementCount)).toEqual(Array(48).fill(50));
  expect(parts().filter((part) => !part.matches("[data-full]"))).toEqual([parts().at(-1)]);
  const last = parts().at(-1)!;
  view.rerender(<Markdown text={`${text}다음 글`} open keep="1:text" />);
  expect(parts()).toHaveLength(49);
  expect(parts()[47]).toBe(last);
  expect(last).toHaveAttribute("data-full");
});

it("a short answer has no box around its chunks that could be left out", () => {
  const view = render(<Markdown text={"문단\n\n```\nx\n```\n\n끝"} open={false} keep="1:text" />);
  expect(view.container.querySelectorAll("[data-chunk]")).toHaveLength(3);
  expect(view.container.querySelector("[data-full]")).toBeNull();
});

it("a list that goes on in the next part has no space between the two", () => {
  const code = Array.from({ length: 49 }, (_, i) => `\`\`\`\nx = ${i};\n\`\`\`\n`).join("");
  const items = (count: number) => Array.from({ length: count }, (_, i) => `- 항목 ${i}\n`).join("");
  const view = render(<Markdown text={`${code}${items(41)}`} open keep="1:text" />);
  const chunk = (index: number) => view.container.querySelector(`[data-chunk="${index}"]`)!;
  expect(chunk(49).parentElement).not.toBe(chunk(50).parentElement);
  expect(chunk(49)).toHaveAttribute("data-goes-on");
  expect(chunk(48)).not.toHaveAttribute("data-goes-on");
  expect(chunk(50)).toHaveAttribute("data-continued");
  expect(chunk(50)).not.toHaveAttribute("data-goes-on");
});

it("the_end_of_an_answer_draws_only_what_reads_differently", () => {
  const table = (i: number) => `문단 ${i}\n\n| a | b |\n|---|---|\n| ${i} | 2 |\n\n`;
  const text = Array.from({ length: 1200 }, (_, i) => table(i)).join("");
  const view = render(<Markdown text={text} open keep="1:text" />);
  made.count = 0;
  view.rerender(<Markdown text={text} open={false} keep="1:text" />);
  expect(made.count).toBeLessThan(400);
});

const growing = Array.from(
  { length: 300 },
  (_, i) => `## ${i}\n\n${"word ".repeat(44)}\n\n\`\`\`\nx = ${i};\n\`\`\`\n\n`,
).join("");

it("formats the tail first while keeping distant code searchable", async () => {
  const view = render(<Markdown text={growing} open keep="4:answer" />);
  expect(view.container.textContent).toContain("x = 0;");
  expect(view.container.textContent).toContain("x = 299;");
  expect(view.container.querySelectorAll("pre").length).toBeLessThanOrEqual(50);
  expect(view.container.querySelectorAll("p").length).toBeLessThanOrEqual(50);
  await waitFor(() => expect(view.container.querySelectorAll("pre")).toHaveLength(300), { timeout: 20000 });
  expect([...view.container.querySelectorAll("pre")].map((node) => node.textContent)).toEqual(
    Array.from({ length: 300 }, (_, i) => `x = ${i};`),
  );
});

it("draws a long code block folded from the first moment", async () => {
  const long = `\`\`\`\n${Array.from({ length: 41 }, (_, i) => `line ${i};`).join("\n")}\n\`\`\`\n\n`;
  const view = render(<Markdown text={long + growing} open keep="4:answer" />);
  const words = () => view.container.textContent;
  expect(view.container.querySelector("[data-pending-part]")).not.toBeNull();
  expect(words()).toContain("line 29;");
  expect(words()).not.toContain("line 30;");
  await waitFor(() => expect(view.container.querySelectorAll("pre")).toHaveLength(301), { timeout: 20000 });
  expect(words()).not.toContain("line 30;");
});

it("formats the saved chunk immediately", () => {
  const view = render(
    <ReadingPlace.Provider value={{ position: 4, chunk: 259, offset: 2, last: 4, atMs: 42 }}>
      <Markdown text={growing} open keep="4:answer" />
    </ReadingPlace.Provider>,
  );
  expect(view.container.querySelector('[data-chunk="259"]')).toHaveTextContent("x = 129;");
  expect(view.container.querySelector("[data-pending-part]")).not.toBeNull();
  expect(view.container.querySelector('[data-chunk="259"] pre')).toHaveTextContent("x = 129;");
});

it("keeps a selected paragraph and its saved chunk mounted during a large append", async () => {
  const head = "read here\n\n```\ncode\n```\n\n";
  const view = render(<Markdown text={head} open keep="8:answer" />);
  const saved = view.container.querySelector("[data-chunk]")!;
  const paragraph = saved.querySelector("p")!.firstChild!;
  const selection = getSelection()!;
  selection.setBaseAndExtent(paragraph, 0, paragraph, 4);
  const text = head + "x".repeat(300000) + "\n\nfinished";
  view.rerender(<Markdown text={text} open keep="8:answer" />);
  expect(saved.isConnected).toBe(true);
  expect(selection.toString()).toBe("read");
  expect(view.container.textContent).not.toContain("finished");
  await waitFor(() => expect(view.container.textContent?.endsWith("finished")).toBe(true));
  expect(view.container.querySelector("[data-chunk]")).toBe(saved);
  expect(selection.anchorNode).toBe(paragraph);
  expect(selection.toString()).toBe("read");
});

it("yields before mounting a long answer that closed while away", async () => {
  const owner = new Map<string, unknown>();
  const text = "x".repeat(300000) + "\n\n" + growing;
  const answer = (open: boolean) => (
    <OpenedContext.Provider value={owner}>
      <Markdown text={open ? text : text + "finished"} open={open} keep="9:answer" />
    </OpenedContext.Provider>
  );
  const first = render(answer(true));
  await waitFor(() => expect(first.container.textContent?.includes("x = 299;")).toBe(true));
  first.unmount();
  let ready = false;
  const tick = new Promise<void>((done) =>
    setTimeout(() => {
      ready = !!document.querySelector("[data-chunk]");
      done();
    }, 0),
  );
  const view = render(answer(false));
  await act(() => tick);
  expect(ready).toBe(false);
  await waitFor(() => expect(view.container.textContent?.endsWith("finished")).toBe(true));
});

it("keeps all headings, links and searchable text in order before presentation finishes", () => {
  const text =
    growing
      .replace("## 1\n", "## 1\n\n[first](https://one.example)\n")
      .replace("## 149\n", "## 149\n\n| cell |\n|---|\n| [second](https://two.example) |\n") +
    "[third](https://three.example)";
  const view = render(<Markdown text={text} open keep="10:answer" />);
  expect(view.container.querySelector("[data-pending-part]")).not.toBeNull();
  expect([...view.container.querySelectorAll("h4")].map((node) => node.textContent)).toEqual(
    Array.from({ length: 300 }, (_, i) => String(i)),
  );
  expect([...view.container.querySelectorAll("a")].map((link) => link.title)).toEqual([
    "https://one.example",
    "https://two.example",
    "https://three.example",
  ]);
  expect(view.container.textContent).toContain("x = 149;");
  expect(view.container.textContent).toContain("word word word");
});

it("does not replace selected plain text when its formatting is due", async () => {
  const view = render(<Markdown text={growing} open keep="12:answer" />);
  const code = view.container.querySelector('[data-chunk="1"]')!.firstChild!;
  const selection = getSelection()!;
  selection.setBaseAndExtent(code, 0, code, 1);
  await waitFor(() => expect(view.container.querySelector('[data-chunk="51"] pre')).not.toBeNull());
  expect(selection.toString()).toBe("x");
  selection.removeAllRanges();
  await waitFor(() => expect(view.container.querySelector('[data-chunk="1"] pre')).not.toBeNull());
});
