import { Text as Doc } from "@codemirror/state";
import { expect, onTestFinished, test } from "vitest";
import { dressCallouts, foldCallout } from "./dressCallouts";
import { pickedBlocks } from "./readMarks";
import { sections } from "./readSections";
import { readWindow } from "./readWindow";

function reading(quotes: string[][]) {
  const viewport = document.createElement("section");
  const host = document.createElement("div");
  viewport.append(host);
  document.body.append(viewport);
  let html = "";
  let source = "";
  const add = (body: string) => {
    html += `<span data-at="${source.length}"></span>\n${body}\n`;
    source += body + "\n\n";
  };
  for (const group of quotes) {
    for (let i = group.length; i < 36; i++) add(`<p>${"문단 ".repeat(16)}</p>`);
    for (const quote of group) add(quote);
  }
  const result = { html, mermaid: [] };
  const parts = sections(result)!;
  expect(parts).toHaveLength(quotes.length);
  let previews = 0;
  const windowed = readWindow(
    host,
    result,
    parts,
    (fragment, purpose) => {
      if (fragment.firstElementChild?.localName === "blockquote") previews++;
      dressCallouts(fragment, purpose);
    },
    () => {},
  );
  onTestFinished(() => {
    document.getSelection()?.removeAllRanges();
    windowed.stop();
    viewport.remove();
  });
  windowed.start();
  const section = (i: number) => host.querySelector<HTMLElement>(`[data-reading-section="${i}"]`)!;
  const doc = Doc.of(source.split("\n"));
  return {
    parts,
    section,
    picked: () => pickedBlocks(host, windowed.marks, doc),
    show: (i: number) => windowed.prepare(parts[i]!.at),
    previews: () => previews,
  };
}

const closed = "<blockquote><p>[!note]- 접힌 제목<br>숨은 글</p></blockquote>";
const open = "<blockquote><p>[!note]+ 펼친 제목<br>보이는 글</p></blockquote>";
const plain = "<blockquote><p>[!tip] 제목 <em>강조</em></p></blockquote>";

test("repeat quotes share only the dressed preview, never offsets or a user's fold state", () => {
  const { parts, section, show, previews } = reading(Array.from({ length: 12 }, () => [closed, open]));
  expect(previews()).toBe(1);
  for (const i of [3, 11]) {
    expect(section(i)).toHaveTextContent("접힌 제목");
    expect(section(i)).not.toHaveTextContent("숨은 글");
    expect(section(i)).toHaveTextContent("보이는 글");
    expect(section(i).tabIndex).toBe(0);
    expect(parts[i]!.groups.at(-1)!.offsets.at(-1)!.at).toBe(parts[i]!.callouts!.lines.at(-1)!.at);
  }
  show(11);
  const button = section(11).querySelector<HTMLElement>("[data-callout-fold]")!;
  foldCallout(button, section(11).querySelector<HTMLElement>("[data-callout-body]")!, false);
  show(0);
  expect(section(11)).toHaveTextContent("숨은 글");
  expect(section(3)).not.toHaveTextContent("숨은 글");
  show(3);
  expect(section(3).querySelector("[data-callout-body]")).toHaveAttribute("hidden");
  show(11);
  expect(section(11).querySelector("[data-callout-body]")).not.toHaveAttribute("hidden");
});

test("offscreen quotes keep different titles, order, controls and raw siblings separate", () => {
  const extra = closed + '<p>형제 <img src="https://example.invalid/outside" alt="빈 그림"></p>';
  const { section, previews } = reading([
    [],
    [],
    [closed, open],
    [open, closed],
    [plain],
    [extra],
    [closed, open],
    [open, closed],
    [plain],
    [extra],
  ]);
  expect(previews()).toBe(4);
  for (const i of [2, 6]) {
    expect(section(i).textContent).toMatch(/접힌 제목.*펼친 제목/s);
    expect(section(i + 1).textContent).toMatch(/펼친 제목.*접힌 제목/s);
    expect(section(i + 2)).toHaveTextContent("제목 강조");
    expect(section(i + 2)).not.toHaveAttribute("tabindex");
    expect(section(i + 3)).toHaveTextContent("형제");
    expect(section(i + 3).querySelector("img, a, button")).toBeNull();
  }
});

test("cached callouts release ordinary scan lines and preserve their source after a fold changes", () => {
  const paragraph = "<p>&amp;amp; 뒤</p>";
  const code = "<pre><code>  들여쓰기\n</code></pre>";
  const group = ["<h2>경계</h2>", closed, paragraph, code];
  const { parts, section, show, picked } = reading(Array.from({ length: 9 }, () => group));
  // Check the first preview and one that reused its labels.
  for (const i of [2, 8]) {
    expect(parts[i]!.callouts!.lines).toHaveLength(1);
    expect(parts[i]!.callouts!.lines[0]!.callout).toBeDefined();
  }
  show(8);
  const box = section(8);
  foldCallout(box.querySelector("[data-callout-fold]")!, box.querySelector("[data-callout-body]")!, false);
  show(0);
  expect(box.querySelector("h2")).toHaveTextContent("경계");
  const text = box.lastChild as Text;
  expect(text.data).toContain("숨은 글\n&amp; 뒤\n  들여쓰기\n");
  expect(section(2)).not.toHaveTextContent("숨은 글");
  const at = text.data.indexOf("뒤");
  document.getSelection()!.setBaseAndExtent(text, at, text, at + 1);
  expect(picked()).toBe(paragraph);
});

test("a link selected in a repeated title keeps its own source span on focus", () => {
  const link = '<blockquote><p>[!tip] <a href="local.md">표시</a></p></blockquote>';
  const { section, previews, picked } = reading(Array.from({ length: 9 }, () => [link]));
  expect(previews()).toBe(1);
  const box = section(8);
  const group = box.firstChild as Text;
  const at = group.data.indexOf("표시");
  const selected = document.getSelection()!;
  selected.setBaseAndExtent(group, at + 2, group, at);
  expect(picked()).toBe(link);
  box.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
  expect(document.activeElement).toHaveAttribute("data-href", "local.md");
  expect(box.querySelector("a[href]")).toBeNull();
  expect(selected.toString()).toBe("표시");
  expect(picked()).toBe(link);
});

test("unexpected source marks and oversized quotes always go through the full preview", () => {
  const marked = closed + '<span DATA-AT="30"></span>';
  const large = open.replace("보이는 글", "글".repeat(4096));
  const { previews } = reading([[], [], [marked], [marked], [large], [large]]);
  expect(previews()).toBe(4);
});
