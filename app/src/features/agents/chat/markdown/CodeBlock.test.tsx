import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { tokenColors } from "../../../../ui/code/theme";
import { OpenedContext } from "../opened";
import { CodeBlock } from "./CodeBlock";
import * as highlight from "./highlight";
import { Markdown } from "./Markdown";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const lines = (count: number) => Array.from({ length: count }, (_, i) => `let x${i} = ${i};`).join("\n");

function block(props: Partial<Parameters<typeof CodeBlock>[0]> = {}, opened = new Map<string, unknown>()) {
  return (
    <OpenedContext.Provider value={opened}>
      <CodeBlock info="" code="" open={false} keep="1:code" {...props} />
    </OpenedContext.Provider>
  );
}
const pre = (container: HTMLElement) => container.querySelector("pre")!;
const shown = (container: HTMLElement) => pre(container).textContent!.split("\n").length;

describe("CodeBlock", () => {
  it("folds more than 40 lines to 30 and stays open once shown", () => {
    expect(shown(render(block({ code: lines(40) })).container)).toBe(40);
    expect(screen.queryByRole("button", { name: /모두 보기/ })).not.toBeInTheDocument();
    cleanup();

    const opened = new Map<string, unknown>();
    const first = render(block({ code: lines(41) }, opened));
    expect(shown(first.container)).toBe(30);
    const more = screen.getByRole("button", { name: "모두 보기 (41줄)" });
    expect(more).toHaveAttribute("data-more");
    // For a copy: the button says it on the screen.
    expect(screen.getByText("처음 30줄만 보입니다 · 나머지 11줄")).not.toBeVisible();
    fireEvent.click(more);
    expect(screen.queryByText(/줄만 보입니다/)).not.toBeInTheDocument();
    expect(shown(first.container)).toBe(41);
    first.unmount();
    expect(shown(render(block({ code: lines(41) }, opened)).container)).toBe(41);
  });

  it("does not fold a block that grew on screen", () => {
    const opened = new Map<string, unknown>();
    const view = render(block({ code: lines(10), open: true }, opened));
    view.rerender(block({ code: lines(120), open: true }, opened));
    expect(shown(view.container)).toBe(120);
    view.rerender(block({ code: lines(120) }, opened));
    expect(shown(view.container)).toBe(120);
  });

  it("copies the code without the fence and says so for a while", async () => {
    const writeText = vi.fn(async () => {});
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    vi.useFakeTimers();
    render(block({ info: "ts", code: lines(41) }));
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "복사" })));
    expect(writeText).toHaveBeenCalledExactlyOnceWith(lines(41));
    expect(screen.getByRole("button", { name: "복사했습니다" })).toBeInTheDocument();
    act(() => void vi.advanceTimersByTime(1500));
    expect(screen.getByRole("button", { name: "복사" })).toBeInTheDocument();
  });

  it.each(["rust", "rs", "rust,no_run"])("colours %s", async (info) => {
    const view = render(block({ info, code: "fn main() { let a = 1; }" }));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).not.toBeNull());
    expect(pre(view.container).textContent).toBe("fn main() { let a = 1; }");
  });

  it("leaves an unknown language without colour", async () => {
    const paint = vi.spyOn(highlight, "parseCode");
    const view = render(block({ info: "없는말", code: "fn main() {}" }));
    await act(async () => {});
    expect(view.container.querySelector('[class*="tok-"]')).toBeNull();
    expect(paint).not.toHaveBeenCalled();
  });

  it("parses only the shown lines of a folded block", async () => {
    const parse = vi.spyOn(highlight, "parseCode");
    const view = render(block({ info: "rs", code: lines(20_000) }));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).not.toBeNull());
    expect(parse.mock.calls.map(([, code]) => code.split("\n").length)).toEqual([30]);
  });

  it("gives every class the colour of the editor", async () => {
    for (const { name, style } of tokenColors) expect(highlight.tokenStyle(`tok-${name}`)).toEqual(style);
    const view = render(block({ info: "ts", code: 'const a: number = f("s") /* c */;' }));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).not.toBeNull());
    for (const span of view.container.querySelectorAll<HTMLElement>('[class^="tok-"]')) {
      const color = tokenColors.find(({ name }) => `tok-${name}` === span.className.split(" ")[0])!;
      expect(span.style.color).toBe(color.style.color ?? "");
    }
  });

  it("colours the added and removed lines of a diff", async () => {
    const view = render(block({ info: "diff", code: "+a\n-b" }));
    await waitFor(() => expect(view.container.querySelector(".tok-inserted")).not.toBeNull());
    expect(view.container.querySelector<HTMLElement>(".tok-inserted")!.style.color).toBe("var(--ok)");
    expect(view.container.querySelector<HTMLElement>(".tok-deleted")!.style.color).toBe("var(--danger)");
  });

  it("colours the earlier lines again once the block is closed", async () => {
    const opened = new Map<string, unknown>();
    const head = `let a = 1;\n${"let b = 2;\n".repeat(120)}`;
    const view = render(block({ info: "rs", code: `/*\n${head}`, open: true }, opened));
    await waitFor(() => expect(view.container.querySelector('[class^="tok-"]')).not.toBeNull());
    view.rerender(block({ info: "rs", code: `/*\n${head}*/`, open: true }, opened));
    view.rerender(block({ info: "rs", code: `/*\n${head}*/` }, opened));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).toBeNull());
    expect(view.container.querySelectorAll(".tok-comment").length).toBeGreaterThan(0);
    expect(pre(view.container).textContent).toBe(`/*\n${head}*/`);
  });

  it("gives the parser neither a very long line nor what follows it", async () => {
    const parse = vi.spyOn(highlight, "parseCode");
    const long = `let a = "${"x".repeat(10_000)}";`;
    const view = render(block({ info: "rs", code: `${lines(3)}\n${long}\nlet z = 9;`, open: true }));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).not.toBeNull());
    view.rerender(block({ info: "rs", code: `${lines(3)}\n${long}\nlet z = 9;\nlet y = 8;`, open: true }));
    expect(parse.mock.calls.map(([, code]) => code)).toEqual(parse.mock.calls.map(() => lines(3)));
    expect(pre(view.container).textContent).toContain(long);
  });

  it("gives the parser nothing of a single very long line", async () => {
    const parse = vi.spyOn(highlight, "parseCode");
    const view = render(block({ info: "json", code: `[${"1,".repeat(20_000)}1]` }));
    await waitFor(() => expect(parse).toHaveBeenCalled());
    expect(parse.mock.calls.map(([, code]) => code.length)).toEqual([0]);
    expect(view.container.querySelector('[class*="tok-"]')).toBeNull();
  });

  it("gives the parser at most 5000 lines and 200,000 characters", () => {
    expect(highlight.colouredPart(lines(5_001))).toBe(lines(5_000));
    const wide = Array.from({ length: 100 }, () => "y".repeat(9_999)).join("\n");
    expect(highlight.colouredPart(wide)).toBe(wide.slice(0, 199_999));
  });

  it("goes on from the earlier parse when a block closes", async () => {
    const parse = vi.spyOn(highlight, "parseCode");
    const opened = new Map<string, unknown>();
    const view = render(block({ info: "rs", code: lines(10), open: true }, opened));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).not.toBeNull());
    view.rerender(block({ info: "rs", code: lines(10) }, opened));
    const [first, closed] = parse.mock.results.slice(-2);
    expect(parse).toHaveBeenCalledTimes(2);
    expect(closed!.value).toBe(first!.value);
  });
});

it("finds line boundaries only in the tail of a growing code block", () => {
  const head = lines(2500);
  const next = head + "\nconst last = 1;";
  const markdown = (code: string) => <Markdown text={"```\n" + code} open keep="7:answer" />;
  const view = render(markdown(head));
  const first = pre(view.container).firstElementChild;
  const find = vi.spyOn(String.prototype, "indexOf");
  const split = vi.spyOn(String.prototype, "split");
  const count = (contexts: unknown[]) => contexts.filter((code) => code === next).length;
  try {
    view.rerender(markdown(next));
    // The fold threshold, then at most two groups of 50 lines and the new line.
    expect(count(find.mock.contexts)).toBeLessThan(200);
    expect(count(split.mock.contexts)).toBe(0);
  } finally {
    find.mockRestore();
    split.mockRestore();
  }
  expect(pre(view.container).firstElementChild).toBe(first);
  expect(pre(view.container).textContent).toBe(next);
});

it("keeps blank lines at group boundaries when the tail changes or is replaced", () => {
  const opened = new Map<string, unknown>();
  const head = lines(49) + "\n\n";
  const view = render(block({ code: head, open: true }, opened));
  for (const code of [head + "\n", head + "\nlast", lines(101), lines(1)]) {
    view.rerender(block({ code, open: true }, opened));
    expect(pre(view.container).textContent).toBe(code);
  }
});
