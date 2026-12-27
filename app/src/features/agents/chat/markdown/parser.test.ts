import { parser as commonmark, GFM, InlineContext } from "@lezer/markdown";
import { describe, expect, it, vi } from "vitest";
import { parser } from "./parser";

const strong = (text: string) => {
  const found: string[] = [];
  parser.parse(text).iterate({
    enter: (node) => {
      if (node.name === "StrongEmphasis") found.push(text.slice(node.from, node.to));
    },
  });
  return found;
};

describe("parser", () => {
  it("reads a long run of spaces only once, preserving the grammar's line breaks and offsets", () => {
    const spaces = " ".repeat(128);
    const text = `- first${spaces}**word**${spaces}\n  next\\\n  **end**${spaces}\n`;
    const expected = commonmark.configure(GFM).parse(text);
    const char = vi.spyOn(InlineContext.prototype, "char");
    try {
      const actual = parser.parse(text);
      expect(char.mock.calls.length).toBeLessThan(text.length * 8);
      const spans = (tree: typeof expected) => {
        const nodes: [string, number, number][] = [];
        tree.iterate({
          enter: ({ name, from, to }) => {
            nodes.push([name, from, to]);
          },
        });
        return nodes;
      };
      expect(spans(actual)).toEqual(spans(expected));
    } finally {
      char.mockRestore();
    }
  });

  it.each([
    ["**굵게(설명)**는", "**굵게(설명)**"],
    ['**"굵게"**는', '**"굵게"**'],
    ["**100%**를", "**100%**"],
    ["**`code`**를", "**`code`**"],
    ["앞**(괄호)**", "**(괄호)**"],
  ])("reads %s as one strong text", (text, part) => {
    expect(strong(text)).toEqual([part]);
  });

  it("closes a strong text that a CJK letter opened with a plain one", () => {
    expect(strong("**한글(a)** b")).toEqual(["**한글(a)**"]);
  });

  it.each(["**foo(bar)**baz", "a ** b ** c"])("keeps %s without strong text", (text) => {
    expect(strong(text)).toEqual([]);
  });

  it.each(["***강조(a)***는", "*기울임(a)*은"])("leaves %s to the grammar", (text) => {
    expect(parser.parse(text).toString()).toBe(commonmark.configure(GFM).parse(text).toString());
  });
});
