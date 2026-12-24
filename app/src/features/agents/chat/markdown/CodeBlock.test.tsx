import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { codeColors } from "../../../../ui/code/theme";
import { OpenedContext } from "../opened";
import { CodeBlock } from "./CodeBlock";
import * as highlight from "./highlight";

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
    fireEvent.click(more);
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
    for (const { name, style } of codeColors) expect(highlight.tokenStyle(`tok-${name}`)).toEqual(style);
    const view = render(block({ info: "ts", code: 'const a: number = f("s") /* c */;' }));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).not.toBeNull());
    for (const span of view.container.querySelectorAll<HTMLElement>('[class^="tok-"]')) {
      const color = codeColors.find(({ name }) => `tok-${name}` === span.className.split(" ")[0])!;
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

  it("colours neither a very long line nor what follows line 5000", async () => {
    const long = `let a = "${"x".repeat(10_000)}";`;
    const view = render(block({ info: "rs", code: `${long}\n${lines(5_001)}`, open: true }));
    await waitFor(() => expect(view.container.querySelector(".tok-keyword")).not.toBeNull());
    expect(pre(view.container).textContent).toContain("let x5000 = 5000;");
    const coloured = [...view.container.querySelectorAll(".tok-number")].map((span) => span.textContent);
    expect(coloured).toContain("4998");
    expect(coloured).not.toContain("5000");
    expect(view.container.querySelector(".tok-string")).toBeNull();
  });
});
