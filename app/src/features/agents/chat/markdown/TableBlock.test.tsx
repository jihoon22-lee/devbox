import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { OpenedContext } from "../opened";
import * as inlineContent from "./inline";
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
    expect(view.container.querySelector("table")!.firstChild).toBe(view.container.querySelector("thead"));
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

  it("resolves links in expanded rows with the final definitions after a return", async () => {
    const opened = new Map<string, unknown>();
    const prefix = "x".repeat(70000) + "\n\n" + table(200) + "| [go][dest] | x |\n\n[dest]: https://example.org/v1";
    const first = render(answer(prefix, true, opened));
    first.unmount();
    const expandedTarget = async (owner: Map<string, unknown>) => {
      const view = render(answer(prefix + "2\n", false, owner));
      fireEvent.click(await screen.findByRole("button", { name: "모두 보기" }));
      const target = view.container.querySelector("tbody a")?.getAttribute("title");
      view.unmount();
      return target;
    };
    const fresh = await expandedTarget(new Map());
    expect(fresh).toBe("https://example.org/v12");
    expect(await expandedTarget(opened)).toBe(fresh);
  });

  it("updates the omitted count without redrawing the first 200 rows", () => {
    const opened = new Map<string, unknown>();
    const view = render(answer(table(201), true, opened));
    const draw = vi.spyOn(inlineContent, "inline");
    try {
      for (let i = 1; i <= 10; i++) {
        view.rerender(answer(table(201 + i), true, opened));
        expect(view.container).toHaveTextContent(`나머지 ${1 + i}줄`);
      }
      expect(draw.mock.calls.length).toBe(0);
    } finally {
      draw.mockRestore();
    }
    view.rerender(answer(table(211), false, opened));
    fireEvent.click(screen.getByRole("button", { name: "모두 보기" }));
    expect(rows(view.container)).toBe(211);
    expect(view.container.querySelector("tbody:last-child tr:last-child td")).toHaveTextContent("210");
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

  const cells = (container: HTMLElement) => container.querySelectorAll("td, th").length;
  const wide = (columns: number, count: number) =>
    `${"|h".repeat(columns)}|\n${"|-".repeat(columns)}|\n${Array.from({ length: count }, (_, i) => `|r${i}|\n`).join("")}`;

  it.each([
    ["too many columns", wide(201, 2)],
    ["too many cells", wide(200, 200)],
    ["thousands of columns", wide(2000, 200)],
  ])("shows a table of %s as its source", (_, text) => {
    const view = render(answer(text));
    expect(cells(view.container)).toBe(0);
    expect(view.container.textContent).toContain(text.trimEnd());
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("shows the source of the rows behind [모두 보기] that would be too many cells", () => {
    const view = render(answer(wide(10, 2100)));
    expect(cells(view.container)).toBe(2010);
    fireEvent.click(screen.getByRole("button", { name: "모두 보기" }));
    expect(cells(view.container)).toBeLessThanOrEqual(20_000);
    expect(cells(view.container)).toBeGreaterThan(19_000);
    for (const row of ["r0", "r1998", "r1999", "r2099"]) expect(view.container.textContent).toContain(row);
    expect(screen.queryByRole("button")).not.toBeInTheDocument();
  });

  it("keeps every line of the rows when one of them ends the table for the grammar", () => {
    const lines = Array.from({ length: 280 }, (_, i) => (i === 209 ? "<div> | n209." : `n${i}. | x`));
    const view = render(answer(`a | b\n---|---\n${lines.join("\n")}\n`));
    fireEvent.click(screen.getByRole("button", { name: "모두 보기" }));
    const shown = view.container.textContent!;
    const places = lines.map((_, i) => shown.indexOf(`n${i}.`));
    expect(places.filter((place) => place < 0)).toEqual([]);
    expect(places).toEqual([...places].sort((a, b) => a - b));
  });
});
