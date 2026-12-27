import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Markdown } from "./Markdown";
import s from "./Markdown.module.css";

const paragraph = "word ".repeat(5400);
const fences = Array.from({ length: 105 }, (_, i) => `~~~\ncode ${i}\n~~~\n\n`).join("");
const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "Markdown.module.css"), "utf8");

beforeEach(() => {
  // The keyboard can reach a distant part before the viewport observer sees it.
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function distant(control: string) {
  // Vitest supplies module class names but does not load the style sheet into jsdom.
  const sheet = css.replace(/\.(part|chunk)\b/g, (_, key: "part" | "chunk") => `.${s[key]}`);
  const { container } = render(
    <>
      <style>{sheet}</style>
      <Markdown text={`${paragraph}\n\n${control}\n\n${fences}`} keep="1:answer" open onPath={() => {}} />
    </>,
  );
  const parts = container.querySelectorAll<HTMLElement>("[data-pending-part]");
  return { first: parts[0]!, next: parts[1]! };
}

it.each(["src/test.ts", "[docs](https://example.invalid)"])(
  "lets a focused %s outgrow the preview estimate",
  (text) => {
    const { first, next } = distant(text);
    const target = first.querySelector<HTMLElement>("[data-selectable]")!;
    act(() => target.focus());
    expect(target).toHaveFocus();
    expect(getComputedStyle(first).minHeight).toBe("max-content");
    expect(getComputedStyle(next).minHeight).not.toBe("max-content");
  },
);

it("lays out the wrapped paragraph before scrolling to the real code copy button", () => {
  const { first } = distant("");
  act(() => first.querySelector("button")!.focus());
  expect(document.activeElement?.closest("[data-chunk]")?.querySelector("pre")?.textContent).toBe("code 0");
  const before = first.querySelector<HTMLElement>("[data-chunk]")!;
  expect(getComputedStyle(before).contentVisibility).toBe("visible");
});
