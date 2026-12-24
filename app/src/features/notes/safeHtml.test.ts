import { expect, test } from "vitest";
import { sanitizePreview } from "./safeHtml";

function clean(html: string): HTMLElement {
  const host = document.createElement("div");
  host.append(sanitizePreview(html));
  return host;
}

test("only the renderer's classes stay; the element and its text stay", () => {
  const host = clean(
    '<div class="_overlay_133ad_1"></div><div class="_content_133ad_8"><h2>비밀 저장소가 잠겼습니다</h2><a href="https://example.invalid/">다시 열기</a></div>',
  );
  expect(host.querySelector("[class]")).toBeNull();
  expect(host).toHaveTextContent("비밀 저장소가 잠겼습니다다시 열기");
});

test("the renderer's four kinds stay, without the names beside them", () => {
  const kept = [
    "language-rust",
    "mermaid-block",
    "md-image-missing",
    "footnote-reference",
    "footnote-definition-label",
  ];
  const host = clean(kept.map((name) => `<span class="${name} _x">a</span>`).join(""));
  expect([...host.children].map((el) => el.getAttribute("class"))).toEqual(kept);
  expect(clean('<i class="xlanguage-a mermaid-blocks"></i>').querySelector("[class]")).toBeNull();
});

test("a wiki link is a link and its href is ignored", () => {
  const link = clean('<a data-wiki="노트#제목" href="x.md">노트</a>').querySelector("a") as HTMLAnchorElement;
  expect(link.dataset.wiki).toBe("노트#제목");
  expect(link.getAttribute("role")).toBe("link");
  expect(link.getAttribute("tabindex")).toBe("0");
  expect(link.hasAttribute("href") || link.hasAttribute("data-href")).toBe(false);
});

test("a wiki target longer than 512 bytes is removed", () => {
  const fits = clean(`<a data-wiki="${"a".repeat(512)}">a</a>`).querySelector("a");
  expect(fits?.hasAttribute("data-wiki")).toBe(true);
  // 171 Korean letters are 513 bytes.
  const long = clean(`<a data-wiki="${"가".repeat(171)}" href="x.md">a</a>`).querySelector("a");
  expect(long?.attributes).toHaveLength(0);
});
