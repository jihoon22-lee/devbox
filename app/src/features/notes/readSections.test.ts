import { expect, test } from "vitest";
import { sections } from "./readSections";

const body = Array.from({ length: 180 }, (_, i) => {
  const mark = `<span data-at="${i * 100}"></span>`;
  return mark + `<p>${"가".repeat(80)}</p>\n`;
}).join("");

function layout(tail: string) {
  return sections({ html: `${body}<span data-at="18000"></span>${tail}`, mermaid: [] });
}

const endings = ["</em>", "</em >", '</em title="a > b">'];

test.each(endings)("nested inline tags keep the final heading and its link with %s", (end) => {
  const heading = `<h3><a title="a > b" href="a.md">첫 <em>제목${end}</a><img alt="꽃🌷"></h3>`;
  const last = layout(heading)?.at(-1);
  expect(last?.controls).toBe(true);
  expect(last?.groups.at(-1)).toEqual({
    heading: "h3",
    value: "첫 제목꽃🌷",
    offsets: [{ at: 18_000, end: Number.POSITIVE_INFINITY, start: 0, stop: 7 }],
  });
});

test.each([
  "<p>본문</p-extra>",
  "<pre>본문</p>",
  "<h2>본문</h3>",
  "<p><em>본문</p></em>",
  "<p>본문</p",
  "<p>본문</p></p>",
  '<p>본문</p title="a > b>',
  '<p title="a > b>본문</p>',
])("malformed markup keeps the full preview for %s", (tail) => {
  expect(layout(tail)).toBeNull();
});

test("only lowercase ASCII letters can start a name, followed by letters, digits or hyphens", () => {
  const valid = "<h2><a0-z9->첫<br/>줄</a0-z9-></h2>";
  expect(layout(valid)?.at(-1)?.groups.at(-1)?.value).toBe("첫\n줄");
  for (const tag of ["", "0a", "-a", "A", "aZ", "a:", "a_", "a.", "a\n", "a\tb", "a가"]) {
    expect(layout(`<${tag}>본문</${tag}>`), JSON.stringify(tag)).toBeNull();
  }
});
