import { Text as DocText } from "@codemirror/state";
import { expect, test } from "vitest";
import { liftMarks, pickedBlocks } from "./readMarks";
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
  const { page, blocks } = lift(`${at(0)}  <!-- 말 -->\n\t${at(9)}<p>글</p>\n${at(14)}  \n`);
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
    '첫 글<h1>제목</h1>\n<table>\n<tbody><tr><td>칸</td></tr></tbody></table>\n<ul>\n<li>[ ] 글</li></ul>\n<span data-x="1"></span>\n<pre>\n\n코드</pre>';
  const root = sanitizePreview(html);
  const before = document.createElement("div");
  before.append(root.cloneNode(true));
  expect(liftMarks(root)).toEqual([]);
  const after = document.createElement("div");
  after.append(root);
  expect(after.innerHTML).toBe(before.innerHTML);
});

const SOURCE = "# 제목\n\n첫 **문단**\n\n- 하나\n- 둘\n\n그림 앞\n\n![x](a.png)\n\n끝 문단\n";
const PAGE =
  `${at(0)}<h1>제목</h1>\n${at(6)}<p>첫 <strong>문단</strong></p>\n${at(16)}<ul>\n<li>하나</li>\n<li>둘</li>\n</ul>\n` +
  `${at(26)}<p>그림 앞</p>\n${at(32)}<p><img alt="x"></p>\n${at(45)}<p>끝 문단</p>\n`;
/** The page on the screen, with everything between two texts selected. */
function pick(html: string, [from, start]: [string, number], [to, end]: [string, number], doc = SOURCE) {
  document.body.replaceChildren();
  const root = document.body.appendChild(document.createElement("div"));
  const drawn = sanitizePreview(html);
  const blocks = liftMarks(drawn);
  root.append(drawn);
  document.body.append("밖");
  const find = (text: string) => {
    const nodes = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (nodes.nextNode()) if (nodes.currentNode.textContent?.startsWith(text)) return nodes.currentNode;
    throw new Error(text);
  };
  const selection = document.getSelection()!;
  selection.setBaseAndExtent(find(from), start, find(to), end);
  return pickedBlocks(root, blocks, DocText.of(doc.split("\n")));
}

test("what is selected in the reading view is the source of its blocks, whole", () => {
  expect(pick(PAGE, ["제목", 1], ["첫 ", 1])).toBe("# 제목\n\n첫 **문단**");
  // One word of a list is the whole list.
  expect(pick(PAGE, ["둘", 0], ["둘", 1])).toBe("- 하나\n- 둘");
  // Upwards as well, and a picture between them comes along.
  expect(pick(PAGE, ["끝 문단", 1], ["그림 앞", 2])).toBe("그림 앞\n\n![x](a.png)\n\n끝 문단");
});

test("raw text left by a stripped first tag selects its original block", () => {
  const line = "<section>선택할 글</section>";
  const source = `${line}\n\n뒤 문단`;
  const html = `${at(0)}선택할 글\n${at(line.length + 2)}<p>뒤 문단</p>`;
  expect(pick(html, ["선택할 글", 2], ["선택할 글", 0], source)).toBe(line);
  expect(pick(html, ["선택할 글", 1], ["뒤 문단", 1], source)).toBe(source);
});

test("raw text and inline siblings after a comment share one source mark", () => {
  const body = "첫 글<em>강조</em>끝 글";
  const line = `<section>  <!-- 말 -->${body}</section>`;
  const source = `앞 문단\n\n${line}\n\n뒤 문단`;
  const html = `${at(0)}<p>앞 문단</p>\n${at(6)}  <!-- 말 -->${body}\n${at(source.indexOf("뒤 문단"))}<p>뒤 문단</p>`;
  for (const word of ["첫 글", "강조", "끝 글"]) expect(pick(html, [word, 0], [word, 1], source)).toBe(line);
  expect(pick(html, ["앞 문단", 1], ["첫 글", 0], source)).toBe("앞 문단");
});

test("raw text owns a sibling disclosure but leaves its nested marks and the next block alone", () => {
  const opening = "<section>첫 글<details open><summary>열기</summary>";
  const source = `${opening}\n\n안 문단\n\n다음 문단\n\n</details></section>\n\n밖 문단`;
  const html =
    `${at(0)}첫 글<details open><summary>열기</summary>\n${at(source.indexOf("안 문단"))}<p>안 문단</p>\n` +
    `${at(source.indexOf("다음 문단"))}<p>다음 문단</p>\n${at(source.indexOf("</details>"))}</details>\n` +
    `${at(source.indexOf("밖 문단"))}<p>밖 문단</p>`;
  expect(pick(html, ["열기", 0], ["열기", 1], source)).toBe(opening);
  expect(pick(html, ["안 문단", 0], ["안 문단", 1], source)).toBe("안 문단");
  expect(pick(html, ["밖 문단", 0], ["밖 문단", 1], source)).toBe("밖 문단");
});

test.each(["끝", "중간"])("raw text after a closing tag stays separate when selecting %s", (word) => {
  const source = "<div>처음\n\n중간\n\n</div>끝\n\n다음";
  const html =
    `${at(0)}<div>처음\n${at(source.indexOf("중간"))}<p>중간</p>\n` +
    `${at(source.indexOf("</div>"))}</div>끝\n${at(source.indexOf("다음"))}<p>다음</p>`;
  expect(pick(html, [word, 0], [word, word.length], source)).toBe(word === "끝" ? "</div>끝" : "중간");
});

test("an end before the first letter of a block does not take it: three clicks select so", () => {
  expect(pick(PAGE, ["첫 ", 0], ["하나", 0])).toBe("첫 **문단**");
  expect(pick(PAGE, ["끝 문단", 0], ["밖", 0])).toBe("끝 문단");
});

test("an empty diagram awaiting its SVG counts only when selected", () => {
  const source = "첫\n\n```mermaid\ngraph TD; A-->B\n```";
  const html = `${at(0)}<p>첫</p>\n${at(3)}<div class="mermaid-block" data-idx="0"></div>`;
  expect(pick(html, ["첫", 0], ["첫", 1], source)).toBe("첫");
  expect(pick(html, ["첫", 0], ["밖", 0], source)).toBe(source);
  const fallback = html.replace("</div>", "<pre>graph TD; A--&gt;B</pre></div>");
  expect(pick(fallback, ["첫", 0], ["graph", 0], source)).toBe("첫");
});

test("nothing selected, or a selection elsewhere, is nothing", () => {
  expect(pick(PAGE, ["제목", 1], ["제목", 1])).toBe("");
  expect(pick(PAGE, ["밖", 0], ["밖", 1])).toBe("");
  // Two clicks behind the last letter of a line select its end only.
  expect(pick(PAGE, ["둘", 1], ["그림 앞", 0])).toBe("");
});

test("without marks it is the text as it reads", () => {
  const plain = "<h1>제목</h1>\n<p>첫 <strong>문단</strong></p>";
  expect(pick(plain, ["첫 ", 0], ["문단", 1])).toBe("첫 문");
  // Three clicks on the last paragraph end behind the page.
  expect(pick(plain, ["첫 ", 0], ["밖", 0])).toBe("첫 문단");
  // Only the end of a line.
  expect(pick(plain, ["제목", 2], ["첫 ", 0])).toBe("");
  expect(pick(plain, ["문단", 2], ["밖", 0])).toBe("");
  expect(pick(plain, ["밖", 0], ["밖", 1])).toBe("");
});

test("an old page is cut out of the text it was drawn from", () => {
  const old = "옛 글\n\n둘째\n";
  expect(pick(`${at(0)}<p>옛 글</p>\n${at(5)}<p>둘째</p>\n`, ["둘째", 0], ["둘째", 1], old)).toBe("둘째");
});
