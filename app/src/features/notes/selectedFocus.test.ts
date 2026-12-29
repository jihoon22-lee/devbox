import { Text as Doc } from "@codemirror/state";
import { expect, onTestFinished, test, vi } from "vitest";
import { dressCallouts } from "./dressCallouts";
import { pickedBlocks } from "./readMarks";
import { sections } from "./readSections";
import { readWindow } from "./readWindow";

function reader(tail: [string, string][]) {
  const viewport = document.createElement("section");
  const host = document.createElement("div");
  const before = document.createElement("button");
  const after = document.createElement("button");
  viewport.append(before, host, after);
  document.body.append(viewport);
  let source = "";
  let html = "";
  const add = (line: string, markup: string) => {
    html += `<span data-at="${source.length}"></span>\n${markup}\n`;
    source += line + "\n\n";
  };
  for (let i = 0; i < 288; i++) {
    const line = `문단 ${i} ${"글".repeat(64)}`;
    add(line, `<p>${line}</p>`);
  }
  for (const [line, markup] of tail) add(line, markup);
  const result = { html, mermaid: [] };
  const doc = Doc.of(source.split("\n"));
  const windowed = readWindow(host, result, sections(result)!, dressCallouts, () => {});
  windowed.start();
  const selection = document.getSelection()!;
  onTestFinished(() => {
    selection.removeAllRanges();
    windowed.stop();
    viewport.remove();
  });
  const last = host.lastElementChild as HTMLElement;
  expect(last).toHaveAttribute("data-resting");
  const picked = () => pickedBlocks(host, windowed.marks, doc);
  // jsdom collapses the selection after focus() returns from all focusin handlers.
  const enter = (way = "direct") => {
    const relatedTarget = way === "backward" ? after : way === "forward" ? before : null;
    last.dispatchEvent(new FocusEvent("focusin", { bubbles: true, relatedTarget }));
  };
  return { host, last, source, selection, picked, enter, show: (at = doc.length) => windowed.prepare(at) };
}

test.each(["direct", "forward", "backward"])(
  "a %s focus enters a selected resting section without losing the word",
  (way) => {
    const line = "[첫](a.md) **단**_어_ [끝](b.md)";
    const { last, selection, picked, show, enter } = reader([
      ["단어", "<p>단어</p>"],
      [line, '<p><a href="a.md">첫</a> <strong>단</strong><em>어</em> <a href="b.md">끝</a></p>'],
      ["뒤", "<p>뒤</p>"],
    ]);
    const backward = way === "backward";
    const group = last.firstChild as Text;
    const at = group.data.lastIndexOf("단어");
    selection.setBaseAndExtent(group, backward ? at + 2 : at, group, backward ? at : at + 2);
    show();
    expect(last).toHaveAttribute("data-selection-end");
    expect(selection.anchorNode).toBe(group);
    expect(picked()).toBe(line);
    enter(way);
    expect(document.activeElement).toHaveAttribute("data-href", backward ? "b.md" : "a.md");
    expect(last.querySelector("a[href]")).toBeNull();
    expect(last).not.toHaveAttribute("data-selection-end");
    expect(selection.toString()).toBe("단어");
    expect(selection.anchorNode?.parentElement?.localName).toBe(backward ? "em" : "strong");
    expect(selection.focusNode?.parentElement?.localName).toBe(backward ? "strong" : "em");
    expect(picked()).toBe(line);
  },
);

test("daemon line breaks stay single when focus enters a selected paragraph", () => {
  const line = "가\n나\n[다](a.md)";
  const { last, selection, picked, show, enter } = reader([[line, '<p>가<br>\n나<br>\n<a href="a.md">다</a></p>']]);
  const group = last.firstChild as Text;
  selection.setBaseAndExtent(group, group.length, group, 0);
  show();
  expect(last).toHaveAttribute("data-selection-end");
  expect(selection.toString()).toBe("가\n나\n다");
  expect(picked()).toBe(line);
  enter("forward");
  expect(last).not.toHaveAttribute("data-resting");
  expect(document.activeElement).toHaveAttribute("data-href", "a.md");
  expect(selection.anchorNode?.parentElement).toBe(document.activeElement);
  expect(selection.toString()).toBe("가\n나\n다");
  expect(picked()).toBe(line);
});

test.each([
  ["<p>가<br>나</p>", "가\n나"],
  ["<p>가<br>\n<br>\n나</p>", "가\n\n나"],
  ["<p>가<br>\n\n나</p>", "가\n\n나"],
  ["<pre><code>가<br>\n나</code></pre>", "가\n\n나"],
  ["<pre><code>  가&lt;br&gt;\n\n나\n</code></pre>", "  가<br>\n\n나\n"],
])("resting text skips only the writer's line feed after a break outside pre in %s", (html, expected) => {
  const { last } = reader([[html, html]]);
  expect(last.textContent).toBe(expected);
});

test("an empty block at the same offset cannot claim a selected link", () => {
  const line = "[링크](a.md)";
  const { last, selection, picked, enter } = reader([
    ["<div></div>", "<div></div>"],
    [line, '<p><a href="a.md">링크</a></p>'],
  ]);
  const text = last.firstChild!;
  selection.setBaseAndExtent(text, 0, text, 2);
  expect(picked()).toBe(line);
  enter("forward");
  expect(document.activeElement).toHaveAttribute("data-href", "a.md");
  expect(selection.toString()).toBe("링크");
  expect(picked()).toBe(line);
});

test("entering a selected task keeps the far endpoint without rendering the intervening sections", () => {
  const { last, host, selection, picked, enter } = reader([
    ["- [ ] 할 일", '<ul><li><span data-task="20000:0"></span>할 일</li></ul>'],
  ]);
  const far = host.children[2]!.firstChild!;
  const text = last.firstChild as Text;
  selection.setBaseAndExtent(text, text.length, far, 1);
  const original = picked();
  enter();
  expect(document.activeElement).toHaveAttribute("type", "checkbox");
  expect(selection.anchorNode?.textContent).toBe("할 일");
  expect(selection.anchorOffset).toBe(3);
  expect(selection.focusNode).toBe(far);
  expect(selection.focusOffset).toBe(1);
  expect(picked() === original).toBe(true);
  expect(host.querySelectorAll("[data-reading-section]:not([data-resting])").length).toBeLessThanOrEqual(3);
});

test("backward focus reaches the fold button and leaves a hidden link alone", () => {
  const line = "> [!TIP]- 제목\n> [숨김](x.md)";
  const { last, selection, picked, enter } = reader([
    [line, '<blockquote><p>[!TIP]- 제목<br><a href="x.md">숨김</a></p></blockquote>'],
  ]);
  const title = last.firstChild!;
  selection.setBaseAndExtent(title, 0, title, 2);
  enter("backward");
  expect(document.activeElement).toHaveAttribute("aria-expanded", "false");
  expect(selection.toString()).toBe("제목");
  expect(picked()).toBe(line);
});

test("a selected image label cannot be moved to an identically named link", () => {
  const { last, selection, picked, enter } = reader([
    ["![그림](a.png) [그림](b.md)", '<p><img src="data:image/png;base64,AAAA" alt="그림"> <a href="b.md">그림</a></p>'],
  ]);
  const group = last.firstChild!;
  selection.setBaseAndExtent(group, 2, group, 0);
  const original = picked();
  enter();
  expect(last).toHaveAttribute("data-resting");
  expect(selection.anchorNode).toBe(group);
  expect(selection.toString()).toBe("그림");
  expect(picked()).toBe(original);
});

test("task marker line ends preserve the second occurrence of a repeated word", () => {
  const line = "- [ ] 항목\n- [x] 항목";
  const { last, selection, picked, enter } = reader([
    [line, '<ul>\n<li><span data-task="2:0"></span>\n항목</li>\n<li><span data-task="11:1"></span>\n항목</li>\n</ul>'],
  ]);
  const group = last.firstChild as Text;
  const at = group.data.lastIndexOf("항목");
  selection.setBaseAndExtent(group, at + 2, group, at);
  enter("backward");
  expect(document.activeElement).toHaveAttribute("data-task", "11");
  expect(selection.anchorNode?.previousSibling).toBe(document.activeElement);
  expect(selection.toString()).toBe("항목");
  expect(picked()).toBe(line);
});

test("a selection spanning an image keeps its synthetic label between real text endpoints", () => {
  const line = "[첫](a.md)![대체](a.png)끝";
  const { last, selection, picked, enter } = reader([
    [line, '<p><a href="a.md">첫</a><img alt="대체" src="data:image/png;base64,AAAA">끝</p>'],
  ]);
  const group = last.firstChild as Text;
  selection.setBaseAndExtent(group, group.length, group, 0);
  enter("forward");
  expect(selection.toString()).toBe("첫대체끝");
  expect(selection.anchorNode).toBe(group);
  expect(last).toHaveAttribute("data-resting");
  expect(picked()).toBe(line);
});

test.each(["첫", "둘"])("a raw HTML block keeps its source when selecting %s among sibling elements", (word) => {
  const line = '<div><a href="a.md">첫</a></div><div>둘</div>';
  const { last, selection, picked, enter } = reader([
    [line, line],
    ["뒤", "<p>뒤</p>"],
  ]);
  const group = last.firstChild as Text;
  const at = group.data.indexOf(word);
  selection.setBaseAndExtent(group, at, group, at + word.length);
  expect(picked()).toBe(line);
  enter("forward");
  expect(document.activeElement).toHaveAttribute("data-href", "a.md");
  expect(selection.toString()).toBe(word);
  expect(picked()).toBe(line);
});

test("raw text between paragraphs keeps its own source on and off screen", () => {
  const line = "<section>선택할 글</section>";
  const { last, selection, picked, show } = reader([
    ["앞 문단", "<p>앞 문단</p>"],
    [line, "선택할 글"],
    ["뒤 문단", "<p>뒤 문단</p>"],
  ]);
  const group = last.firstChild as Text;
  const at = group.data.indexOf("선택할 글");
  selection.setBaseAndExtent(group, at, group, at + 2);
  expect(picked()).toBe(line);
  selection.removeAllRanges();
  show();
  expect(last).not.toHaveAttribute("data-resting");
  const range = document.createRange();
  range.setStartAfter(last.querySelector("p")!);
  range.setEndBefore(last.querySelector("p:last-of-type")!);
  selection.addRange(range);
  expect(selection.toString().trim()).toBe("선택할 글");
  expect(picked()).toBe(line);
});

test.each([
  ["", ""],
  ["  ", ""],
  ["", "  "],
  [" \t", " \t"],
])("raw text before a link keeps a backwards selection with edge spacing %j and %j", (start, end) => {
  const body = start + '글 📝 &amp; &lt;img&gt; <a href="a.md">링크</a> 끝' + end;
  const line = `<section>${body}</section>`;
  const { last, selection, picked, enter } = reader([[line, body]]);
  const word = "📝 & <img>";
  const group = last.firstChild as Text;
  const at = group.data.indexOf(word);
  selection.setBaseAndExtent(group, at + word.length, group, at);
  expect(picked()).toBe(line);
  enter("forward");
  expect(document.activeElement).toHaveAttribute("data-href", "a.md");
  expect(last.querySelector("img")).toBeNull();
  expect(selection.toString()).toBe(word);
  expect(selection.anchorOffset).toBeGreaterThan(selection.focusOffset);
  expect(picked()).toBe(line);
});

test("focus keeps the selected indentation of code before a link", () => {
  const body = '  글 <a href="a.md">링크</a> 끝  ';
  const line = `<pre>${body}</pre>`;
  const { last, selection, picked, enter } = reader([[line, line]]);
  const group = last.firstChild as Text;
  selection.setBaseAndExtent(group, 0, group, 3);
  expect(picked()).toBe(line);
  enter("forward");
  expect(document.activeElement).toHaveAttribute("data-href", "a.md");
  expect(selection.toString()).toBe("  글");
  expect(picked()).toBe(line);
});

test("text after the final HTML tag keeps its source on and off screen", () => {
  const line = "<div></div>마지막  글 📝 &amp;amp; &lt;img&gt;&nbsp;끝  ";
  const text = "마지막  글 📝 &amp; <img>\u00a0끝";
  const { host, last, source, selection, picked, show } = reader([[line, line]]);
  const check = (resting: boolean) => {
    expect(last.hasAttribute("data-resting")).toBe(resting);
    expect(last.querySelector("img")).toBeNull();
    const tail = last.lastChild as Text;
    expect(tail.data).toBe(resting ? text : text + "  \n");
    selection.setBaseAndExtent(tail, text.length, tail, 0);
    expect(selection.toString()).toBe(text);
    expect(picked()).toBe(line);
    selection.selectAllChildren(host);
    expect(picked()).toBe(source.slice(0, -2));
    selection.removeAllRanges();
  };
  check(true);
  show();
  check(false);
  show(0);
  check(true);
});

test("resting text resolves repeated headings and paragraphs by position without creating each Text in JS", () => {
  const created = vi.spyOn(document, "createTextNode");
  onTestFinished(() => {
    created.mockRestore();
  });
  const title = "## [반복](b.md)";
  const body = "**&lt;img&gt;**";
  const { last, selection, picked, enter } = reader([
    ["## [반복](a.md)", '<h2><a href="a.md">반복</a></h2>'],
    ["&lt;img&gt;", "<p>&lt;img&gt;</p>"],
    [title, '<h2><a href="b.md">반복</a></h2>'],
    ["앞", "<p>앞</p>"],
    [body, "<p><strong>&lt;img&gt;</strong></p>"],
  ]);
  const eager = created.mock.calls.filter(([text]) => text === "반복" || text.includes("<img>"));
  expect(last.querySelector("img, a")).toBeNull();
  const paragraph = last.lastChild as Text;
  const at = paragraph.data.indexOf("<img>");
  expect(at).toBeGreaterThan(0);
  selection.setBaseAndExtent(paragraph, at + 3, paragraph, at);
  expect(picked()).toBe(body);
  const heading = last.querySelectorAll("h2")[1]!.firstChild!;
  selection.setBaseAndExtent(heading, 2, heading, 0);
  expect(picked()).toBe(title);
  enter("backward");
  expect(document.activeElement).toHaveAttribute("data-href", "b.md");
  expect(selection.anchorNode?.parentElement).toBe(document.activeElement);
  expect(selection.anchorOffset).toBe(2);
  expect(picked()).toBe(title);
  expect(eager).toHaveLength(0);
});

test("resting sections keep their heights and links without requesting style and dataset objects on entry", () => {
  const data = vi.spyOn(HTMLElement.prototype, "dataset", "get");
  const style = vi.spyOn(HTMLElement.prototype, "style", "get");
  onTestFinished(() => {
    data.mockRestore();
    style.mockRestore();
  });
  const title = "## [제목](a.md)";
  const { host, last, selection, picked, show } = reader([
    [title, '<h2><a href="a.md" style="color:red" onclick="bad()">제목</a></h2>'],
  ]);
  const touched = new Set<unknown>([...data.mock.contexts, ...style.mock.contexts]);
  const resting = [...host.querySelectorAll("[data-resting]")];
  expect(resting.length).toBeGreaterThan(1);
  expect(last).toHaveAttribute("data-reading-section", String(host.childElementCount - 1));
  expect(last).toHaveAttribute("tabindex", "0");
  expect(Number.parseFloat(last.style.height)).toBeGreaterThan(0);
  const heading = last.querySelector("h2")!.firstChild!;
  selection.setBaseAndExtent(heading, 2, heading, 0);
  expect(picked()).toBe(title);
  selection.removeAllRanges();
  show();
  expect(last).not.toHaveAttribute("data-resting");
  expect(last.style.height).toBe("");
  expect(last.querySelector("a")).toHaveAttribute("data-href", "a.md");
  expect(last.querySelector("[href], [style], [onclick]")).toBeNull();
  expect(resting.filter((box) => touched.has(box)).length).toBe(0);
});

test("resting callouts keep their fold and source without drawing either icon until shown", () => {
  const create = vi.spyOn(document, "createElementNS");
  onTestFinished(() => {
    create.mockRestore();
  });
  const source = "> [!NOTE]- **제목**\n> ![숨김](https://example.invalid/a.png)";
  const { last, selection, picked, show } = reader([
    [
      source,
      '<blockquote><p>[!NOTE]- <strong>제목</strong><br><img alt="숨김" src="https://example.invalid/a.png"></p></blockquote>',
    ],
  ]);
  expect(last.textContent).toBe("제목");
  expect(last).toHaveAttribute("tabindex", "0");
  selection.setBaseAndExtent(last.firstChild!, 2, last.firstChild!, 0);
  expect(picked()).toBe(source);
  selection.removeAllRanges();
  const early = create.mock.calls.filter(([, name]) => name === "svg" || name === "path").length;
  show();
  expect(last.querySelectorAll("svg")).toHaveLength(2);
  expect(last.querySelector("button")).toHaveAttribute("aria-expanded", "false");
  expect(last.querySelector("[data-callout-body]")).toHaveAttribute("hidden");
  expect(last.querySelector("img")).toBeNull();
  expect(last.querySelector("[data-reason]")).toHaveAttribute("data-reason", "remote-blocked");
  expect(early).toBe(0);
});
