import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import type { SearchHit } from "../../rpc/gen/rpc";
import { SearchResults } from "./SearchResults";

afterEach(cleanup);

test("marks the title and snippet without changing the button name", () => {
  const hit: SearchHit = {
    root: "vault",
    path: "a.md",
    title: "서버재시작",
    line: null,
    titleRangesUtf16: [
      [2, 5],
      [4, 5],
      [5, 8],
    ],
    snippet: "재시작을 확인",
    rangesUtf16: [[0, 3]],
  };
  render(<SearchResults groups={{ notes: [hit], files: [], code: [] }} projectName={String} onSelect={() => {}} />);
  const row = screen.getByRole("button", { name: "서버재시작a.md재시작을 확인" });
  expect(row.querySelector("strong mark")).toHaveTextContent("재시작");
  expect(row.querySelectorAll("mark")).toHaveLength(2);
});
