import { cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { OpenedContext, rememberReading } from "../opened";
import { Markdown } from "./Markdown";
import { read } from "./read";

afterEach(() => {
  getSelection()?.removeAllRanges();
  cleanup();
  vi.unstubAllGlobals();
});

function watchParts() {
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
}

const unit = (n: number) => `## 제목 ${n}\n\n본문 ${n}\n\n| 항목 |\n|---|\n| 값 ${n} |\n\n~~~\nx = ${n};\n~~~\n\n`;

it("bounds the formatted tail when returning to the end of a medium mixed answer", () => {
  watchParts();
  const opened = new Map<string, unknown>();
  const text = Array.from({ length: 796 }, (_, n) => unit(n)).join("");
  rememberReading(opened, "9:answer", read(text, true));
  const ui = (end: string) => (
    <OpenedContext.Provider value={opened}>
      <Markdown text={text + end} open keep="9:answer" />
    </OpenedContext.Provider>
  );
  const { container, rerender } = render(ui("새 글"));
  expect(container.querySelector("[data-preview-group]")).not.toBeNull();
  const last = [...container.querySelectorAll("[data-part]")].at(-1)!;
  expect(last.textContent).toContain("새 글");
  expect(last.querySelector("pre")?.textContent).toContain("x =");
  expect(last.childElementCount).toBeLessThanOrEqual(12);
  expect(container.textContent).toContain("값 112");
  const button = last.querySelector("button")!;
  button.focus();
  rerender(ui("새 글을 더 받음"));
  expect(document.activeElement).toBe(button);
  expect(container.textContent).toContain("새 글을 더 받음");
});

it("groups distant parts on the first asynchronous parse without regrouping a selected tail on append", async () => {
  watchParts();
  const text = Array.from({ length: 1600 }, (_, n) => unit(n)).join("");
  const ui = (words: string) => <Markdown text={words} open keep="1:answer" />;
  const { container, rerender } = render(ui(text));
  const parts = () => container.querySelectorAll<HTMLElement>("[data-part]");
  expect(parts().length).toBe(0);
  await waitFor(() => expect(parts().length).toBeGreaterThan(0), { timeout: 10000 });
  expect(container.querySelector("[data-preview-group]")).not.toBeNull();
  expect(parts().length).toBeLessThan(42);
  expect(container.textContent).toContain("본문 954");
  const last = [...parts()].at(-1)!;
  expect(last.textContent).toContain("x = 1599;");
  expect(last.childElementCount).toBeLessThanOrEqual(12);
  const picked = [...parts()].at(-2)!;
  const selected = getSelection()!;
  selected.selectAllChildren(picked);
  const before = selected.toString();
  expect(before.length).toBeGreaterThan(0);
  // Add enough to cross a full preview group. A moving boundary would replace the selection.
  const extra = Array.from({ length: 100 }, (_, n) => unit(1600 + n)).join("");
  rerender(ui(text + extra + "도착한 글"));
  expect(picked.isConnected).toBe(true);
  expect(selected.toString()).toBe(before);
  expect(container.textContent).toContain("도착한 글");

  selected.removeAllRanges();
  // A shorter replacement has a new tail. Appending to it must not put that tail
  // back into a group sized for the previous answer.
  const code = "~~~\nx\n~~~\n\n";
  rerender(ui(code.repeat(300)));
  const firstTail = [...parts()].at(-1)!;
  const copy = firstTail.querySelector<HTMLButtonElement>("button")!;
  copy.focus();
  expect(document.activeElement).toBe(copy);
  selected.selectAllChildren(firstTail.querySelector("pre")!);
  expect(selected.toString()).toContain("x");
  rerender(ui(code.repeat(400)));
  expect(firstTail.isConnected).toBe(true);
  expect(document.activeElement).toBe(copy);
  expect(selected.toString()).toContain("x");
});
