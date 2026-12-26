import { expect, test } from "vitest";
import { dressCallouts } from "./dressCallouts";
import { liftMarks } from "./readMarks";
import { sanitizePreview } from "./safeHtml";

/** What the daemon made of a note, dressed. */
function dressed(html: string): HTMLElement {
  const root = sanitizePreview(html);
  dressCallouts(root);
  const host = document.createElement("div");
  host.append(root);
  return host;
}
const title = (quote: Element | null) => quote?.querySelector(":scope > [data-callout-title]");
const body = (quote: Element | null) => quote?.querySelector<HTMLElement>(":scope > [data-callout-body]");

test("the first line is the title, with its icon, and what is under it the body", () => {
  const host = dressed(
    "<blockquote>\n<p>[!WARNING] 큰 <strong>제목</strong><br>\n본문 하나</p>\n<p>둘</p>\n</blockquote>",
  );
  const quote = host.firstElementChild;
  expect(quote?.tagName).toBe("BLOCKQUOTE");
  expect((quote as HTMLElement).dataset.callout).toBe("warn");
  expect(title(quote)?.textContent).toBe("큰 제목");
  expect(title(quote)?.querySelector("strong strong")?.textContent).toBe("제목");
  expect(title(quote)?.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
  expect(title(quote)?.querySelector("button")).toBeNull();
  expect([...(body(quote)?.children ?? [])].map(({ outerHTML }) => outerHTML)).toEqual([
    "<p>본문 하나</p>",
    "<p>둘</p>",
  ]);
  expect(quote?.textContent).not.toContain("[!");
});

test("the link of a title goes there as it is, and a line break without a tag ends it too", () => {
  const root = sanitizePreview('<blockquote><p>[!tip] <a href="b.md">링크</a> 뒤\n본문</p></blockquote>');
  const link = root.querySelector("a");
  dressCallouts(root);
  const quote = root.querySelector("blockquote");
  expect(title(quote)?.querySelector("a")).toBe(link);
  expect(title(quote)?.textContent).toBe("링크 뒤");
  expect(body(quote)?.innerHTML).toBe("<p>본문</p>");
});

test.each([
  ["without a title", "<p>[!NOTE]<br>본문</p>", "안내", "<p>본문</p>"],
  ["of a kind that is not known", "<p>[!모름]</p>\n<p>본문</p>", "모름", "\n<p>본문</p>"],
  ["with a list only", "<p>[!bug]</p>\n<ul>\n<li>하나</li>\n</ul>", "버그", "\n<ul>\n<li>하나</li>\n</ul>"],
  ["with nothing under it", "<p>[!done] 끝</p>", "끝", undefined],
])("a callout %s", (_, html, name, rest) => {
  const quote = dressed(`<blockquote>${html}</blockquote>`).firstElementChild;
  expect(title(quote)?.textContent).toBe(name);
  expect(body(quote)?.innerHTML).toBe(rest);
});

test("text directly before a link in a folded title keeps the link and the hidden body", () => {
  const root = sanitizePreview('<blockquote><p>[!NOTE]- 참고<a href="b.md">문서</a><br>본문</p></blockquote>');
  const link = root.querySelector("a");
  dressCallouts(root);
  const quote = root.querySelector("blockquote");
  expect(title(quote)?.textContent).toBe("참고문서");
  expect(title(quote)?.querySelector("a")).toBe(link);
  expect(title(quote)?.querySelector("button")?.getAttribute("aria-expanded")).toBe("false");
  expect(body(quote)?.hidden).toBe(true);
  expect(body(quote)?.textContent).toBe("본문");
});

test("one in another one is dressed as well", () => {
  const host = dressed("<blockquote><p>[!NOTE] 밖</p><blockquote><p>[!CAUTION] 안<br>글</p></blockquote></blockquote>");
  const [outer, inner] = host.querySelectorAll("blockquote");
  expect(title(outer ?? null)?.textContent).toBe("밖");
  expect(body(outer ?? null)?.contains(inner ?? null)).toBe(true);
  expect([inner?.dataset.callout, title(inner ?? null)?.textContent]).toEqual(["warn", "안"]);
  expect(body(inner ?? null)?.textContent).toBe("글");
});

test.each([
  ["-", true],
  ["+", false],
])("one with %s has a button, and begins as the file says", (sign, hidden) => {
  const quote = dressed(`<blockquote><p>[!TIP]${sign} 접는 안내<br>숨은 글</p></blockquote>`).firstElementChild;
  const button = title(quote)?.querySelector("button");
  expect(button).toHaveAttribute("aria-expanded", String(!hidden));
  expect(button).toHaveAttribute("aria-label", hidden ? "펴기" : "접기");
  expect(button?.type).toBe("button");
  expect(body(quote)?.hidden).toBe(hidden);
  // Nothing to hide.
  expect(dressed(`<blockquote><p>[!TIP]${sign} 글</p></blockquote>`).querySelector("button")).toBeNull();
});

test.each([
  '<blockquote><p><a href="https://e.com">!NOTE</a> 글</p></blockquote>',
  "<blockquote><p>[!] 글</p></blockquote>",
  "<blockquote><p>[!NOTE]<strong>붙은 글</strong></p></blockquote>",
  "<blockquote><p>글<br>[!NOTE] 둘째 줄</p></blockquote>",
  "<blockquote><p><strong>[!NOTE]</strong> 글</p></blockquote>",
  "<blockquote><ul><li>[!NOTE] 항목</li></ul></blockquote>",
  "<p>[!NOTE] 문단</p>",
])("%s stays as it is", (html) => {
  const before = document.createElement("div");
  before.append(sanitizePreview(html));
  expect(dressed(html).innerHTML).toBe(before.innerHTML);
});

test("the text of a note is never read as HTML again", () => {
  const quote = dressed(
    "<blockquote><p>[!&lt;img/src=x&gt;] &lt;b&gt;제목&lt;/b&gt;</p></blockquote>",
  ).firstElementChild;
  expect(title(quote)?.textContent).toBe("<b>제목</b>");
  expect(quote?.querySelector("img, b")).toBeNull();
});

test("the blocks and their places are the same before and after", () => {
  const mark = (at: number) => `<span data-at="${at}"></span>\n`;
  const html = `${mark(0)}<p>앞</p>\n${mark(3)}<blockquote>\n<p>[!NOTE]- 제목<br>글</p>\n<ul>\n<li><span data-task="30:0"></span>일</li>\n</ul>\n</blockquote>\n${mark(40)}<blockquote><p>인용</p></blockquote>\n${mark(50)}<p>끝</p>`;
  const root = sanitizePreview(html);
  const blocks = liftMarks(root);
  const before = blocks.map(({ at, element }) => [at, element]);
  dressCallouts(root);
  expect([...root.children]).toEqual(before.map(([, element]) => element));
  expect(blocks.map(({ at }) => at)).toEqual([0, 3, 40, 50]);
  expect(root.querySelector("[data-callout-body] input[data-task]")).not.toBeNull();
});
