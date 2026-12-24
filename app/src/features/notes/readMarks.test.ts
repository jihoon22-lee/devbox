import { expect, test } from "vitest";
import { liftMarks } from "./readMarks";
import { sanitizePreview } from "./safeHtml";

const at = (n: number) => `<span data-at="${n}"></span>\n`;
function lift(html: string) {
  const root = sanitizePreview(html);
  const blocks = liftMarks(root);
  const page = document.createElement("div");
  page.append(root);
  return { page, blocks: blocks.map((block) => [block.at, block.element.localName, block.element.textContent]) };
}
const boxes = (page: Element) => [...page.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];

test("a mark is the place of the next element and leaves no trace", () => {
  const { page, blocks } = lift(`${at(0)}<h1>제목</h1>\n${at(6)}<p>글 <em>둘</em></p>\n`);
  expect(blocks).toEqual([
    [0, "h1", "제목"],
    [6, "p", "글 둘"],
  ]);
  expect(page.innerHTML).toBe("<h1>제목</h1>\n<p>글 <em>둘</em></p>\n");
});

test("of two marks before one element the later one counts: the first block drew nothing", () => {
  const { page, blocks } = lift(`${at(0)}<!-- 말 -->\n${at(9)}<p>글</p>\n${at(14)}`);
  expect(blocks).toEqual([[9, "p", "글"]]);
  expect(page.innerHTML).not.toContain("data-at");
});

test("raw HTML holds the blocks that follow it, and a raw table takes the marks out of order", () => {
  expect(lift(`${at(0)}<details><summary>더</summary>\n${at(30)}<p>안</p>\n${at(35)}</details>`).blocks).toEqual([
    [0, "details", "더\n안\n"],
    [30, "p", "안"],
  ]);
  // The parser moves what stands between the rows ahead of the table; a mark inside a cell stays there.
  const { blocks } = lift(`${at(0)}<table>\n${at(8)}<tr><td>${at(20)}<p>칸</p></td></tr>\n${at(40)}</table>`);
  expect(blocks).toEqual([
    [40, "table", expect.stringContaining("칸")],
    [20, "p", "칸"],
  ]);
});

test("each task mark becomes a box named by the first line of its item", () => {
  const long = "가".repeat(100);
  const { page } = lift(
    `${at(0)}<ul>\n<li><span data-task="2:0"></span> 남은 <strong>일</strong><br>\n둘째 줄\n<ul><li><span data-task="30:1"></span> 안쪽</li></ul></li>\n` +
      `<li>\n<p><span data-task="50:1"></span> 떨어진 항목</p>\n<p>다음 문단</p>\n</li>\n<li><span data-task="70:0"></span></li>\n<li><span data-task="80:0"></span> ${long}</li>\n</ul>`,
  );
  expect(boxes(page).map((box) => [box.dataset.task, box.checked, box.getAttribute("aria-label")])).toEqual([
    ["2", false, "남은 일"],
    ["30", true, "안쪽"],
    ["50", true, "떨어진 항목"],
    ["70", false, "할 일"],
    ["80", false, "가".repeat(80)],
  ]);
  expect(page.querySelector("span")).toBeNull();
});

test("a table scrolls by itself, once also when it holds another one", () => {
  const { page, blocks } = lift(`${at(0)}<table><tbody><tr><td><table></table></td></tr></tbody></table>`);
  expect(page.innerHTML).toBe(
    '<div data-wide=""><table><tbody><tr><td><table></table></td></tr></tbody></table></div>',
  );
  expect(blocks).toEqual([[0, "table", ""]]);
});

test("HTML without marks, a project file, stays as it is to the byte", () => {
  const html =
    '<h1>제목</h1>\n<table>\n<tbody><tr><td>칸</td></tr></tbody></table>\n<ul>\n<li>[ ] 글</li></ul>\n<span data-x="1"></span>\n<pre>\n\n코드</pre>';
  const root = sanitizePreview(html);
  const before = document.createElement("div");
  before.append(root.cloneNode(true));
  expect(liftMarks(root)).toEqual([]);
  const after = document.createElement("div");
  after.append(root);
  expect(after.innerHTML).toBe(before.innerHTML);
});
