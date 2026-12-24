import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { OpenedContext } from "../opened";
import { Markdown } from "./Markdown";

afterEach(cleanup);

const table = (rows: number) =>
  `| a | b |\n|---|---|\n${Array.from({ length: rows }, (_, i) => `| ${i} | x |`).join("\n")}\n`;

function answer(text: string, open = false, opened = new Map<string, unknown>()) {
  return (
    <OpenedContext.Provider value={opened}>
      <Markdown text={text} open={open} keep="1:text" />
    </OpenedContext.Provider>
  );
}
const rows = (container: HTMLElement) => container.querySelectorAll("tbody tr").length;

describe("TableBlock", () => {
  it("keeps an empty cell in its place", () => {
    const view = render(answer("| a | b | c |\n|:--|:-:|--:|\n| 1 |  | 3 |\n|  | 2 |\n| 1 | 2 | 3 | 4 |"));
    const cells = [...view.container.querySelectorAll("tbody tr")].map((row) =>
      [...row.querySelectorAll("td")].map((cell) => cell.textContent),
    );
    expect(cells).toEqual([
      ["1", "", "3"],
      ["", "2", ""],
      ["1", "2", "3"],
    ]);
    const heads = [...view.container.querySelectorAll<HTMLElement>('thead th[scope="col"]')];
    expect(heads.map((head) => head.textContent)).toEqual(["a", "b", "c"]);
    expect(heads.map((head) => head.style.textAlign)).toEqual(["left", "center", "right"]);
  });

  it("shows 200 rows, and the rest once the answer has ended", () => {
    const opened = new Map<string, unknown>();
    const view = render(answer(table(201), true, opened));
    expect(rows(view.container)).toBe(200);
    expect(view.container).toHaveTextContent("처음 200줄만 보입니다 · 나머지 1줄");
    expect(view.container).toHaveTextContent("전체는 답변이 끝난 뒤에 볼 수 있습니다");
    expect(screen.queryByRole("button")).not.toBeInTheDocument();

    view.rerender(answer(table(201), false, opened));
    const more = screen.getByRole("button", { name: "모두 보기" });
    expect(more).toHaveAttribute("data-more");
    fireEvent.click(more);
    expect(rows(view.container)).toBe(201);
    expect(view.container).not.toHaveTextContent("처음");
    view.unmount();
    expect(rows(render(answer(table(201), false, opened)).container)).toBe(201);
  });

  it("adds 2000 rows at a press to a very long table", () => {
    const view = render(answer(table(5000)));
    expect(rows(view.container)).toBe(200);
    expect(view.container).toHaveTextContent("나머지 4,800줄");
    fireEvent.click(screen.getByRole("button", { name: "2,000줄 더 보기" }));
    expect(rows(view.container)).toBe(2200);
    expect(view.container).toHaveTextContent("처음 2,200줄만 보입니다 · 나머지 2,800줄");
    fireEvent.click(screen.getByRole("button", { name: "2,000줄 더 보기" }));
    fireEvent.click(screen.getByRole("button", { name: "모두 보기" }));
    expect(rows(view.container)).toBe(5000);
    expect([...view.container.querySelectorAll("tbody tr td:first-child")].at(-1)?.textContent).toBe("4999");
  });
});
