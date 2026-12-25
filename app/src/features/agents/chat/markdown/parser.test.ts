import { parser as commonmark, GFM } from "@lezer/markdown";
import { describe, expect, it } from "vitest";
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
