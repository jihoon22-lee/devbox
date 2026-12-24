import { describe, expect, it } from "vitest";
import { hold } from "./hold";

describe("hold", () => {
  it.each(["- ", "-", "---", "==", "**", "+", "``", "~~~", "1.", "12)", "##", ">"])(
    "hides a last line of marks only: %j",
    (mark) => {
      expect(hold(mark)).toBe("");
      expect(hold(`앞 줄\n${mark}`)).toBe("앞 줄\n");
    },
  );

  it("keeps a line of marks that has ended", () => {
    expect(hold("앞 줄\n---\n")).toBe("앞 줄\n---\n");
    expect(hold("2024")).toBe("2024");
  });

  it.each([
    ["| a | b |\n| -", ""],
    ["| a | b |\n", ""],
    ["글\n\n| a | b |\n|---|---|", "글\n\n"],
    ["| a | b |\n|---|---|\n", "| a | b |\n|---|---|\n"],
    ["| a | b |\n|---|---|\n| 1 |", "| a | b |\n|---|---|\n"],
    ["| a |\n|---|\n| 1 |\n", "| a |\n|---|\n| 1 |\n"],
    ["a | b\n|---|---|\n", "a | b\n|---|---|\n"],
  ])("holds the unfinished part of a table: %j", (text, shown) => {
    expect(hold(text)).toBe(shown);
  });

  it.each([
    ["[글](htt", "글"],
    ["보기: [글](https://exa", "보기: 글"],
    ["![그림](", "그림"],
    ["[글](https://example.com)", "[글](https://example.com)"],
    ["a[0] 그리고 [글]", "a[0] 그리고 [글]"],
  ])("shows only the name of an unfinished link: %j", (text, shown) => {
    expect(hold(text)).toBe(shown);
  });

  it.each([
    ["**굵", "**굵**"],
    ["`code", "`code`"],
    ["`a **b", "`a **b`"],
    ["`a**b` 끝", "`a**b` 끝"],
    ["글 **", "글 "],
    ["글 `", "글 "],
    ["**굵게** 다음", "**굵게** 다음"],
    ["- ```sh", "- ```sh"],
  ])("closes or drops an open mark: %j", (text, shown) => {
    expect(hold(text)).toBe(shown);
  });

  it("changes nothing before the last three lines", () => {
    const head = "**열림\n[글](x\n| a |\n";
    expect(hold(`${head}하나\n둘\n**셋`)).toBe(`${head}하나\n둘\n**셋**`);
  });
});
