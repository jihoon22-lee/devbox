import { expect, test, vi } from "vitest";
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

test("plain blocks need no attribute lists and a link needs no live attribute map", () => {
  const plain = "<p>본문 <strong>강조</strong></p>".repeat(36);
  const maps = vi.spyOn(Element.prototype, "attributes", "get");
  const lists = vi.spyOn(Element.prototype, "getAttributeNames");
  try {
    sanitizePreview(`${plain}<a href="a.md">열기</a>`);
    expect(maps).not.toHaveBeenCalled();
    expect(lists.mock.calls.length).toBeLessThanOrEqual(1);
  } finally {
    lists.mockRestore();
    maps.mockRestore();
  }
});

test("removing adjacent attributes keeps source marks, permitted images and keyboard links", () => {
  const host = clean(
    "<svg><text>벡터</text></svg><math><mi>수식</mi></math><script></script><img>" +
      '<span data-at="10" STYLE="color:red" OnClick="x" xlink:href="a" data-task="11:0"></span>' +
      '<a href="a.md" PING="b" target="_blank" class="language-rust other">열기</a>' +
      '<img src="data:image/png;base64,AAAA" srcset="b" onerror="x" alt="그림">',
  );
  expect(host.querySelector("svg, math, script, [style], [onclick], [ping], [target], [srcset], [onerror]")).toBeNull();
  expect(host.querySelector("[data-at]")).toHaveAttribute("data-task", "11:0");
  expect(host.querySelector("[data-at]")?.hasAttribute("xlink:href")).toBe(false);
  const link = host.querySelector("a");
  expect(link).toHaveAttribute("class", "language-rust");
  expect(link).not.toHaveAttribute("href");
  expect(link).toHaveAttribute("data-href", "a.md");
  expect(link).toHaveAttribute("tabindex", "0");
  expect(host.querySelector(".md-image-missing")).toHaveAttribute("data-reason", "remote-blocked");
  expect(host.querySelectorAll("img")).toHaveLength(1);
  expect(host.querySelector("img")).toHaveAttribute("src", "data:image/png;base64,AAAA");
});
