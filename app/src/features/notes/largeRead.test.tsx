import { act, cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { RenderedPreview } from "./RenderedPreview";
import { pickedBlocks, type ReadBlock } from "./readMarks";
import { sections } from "./readSections";
import { linesOf } from "./viewPlace";

const count = 300;
const mark = (at: number) => `<span data-at="${at}"></span>\n`;
const body = Array.from({ length: count }, (_, i) => [
  mark(i * 1000),
  `<h2>절 ${i}</h2>\n`,
  mark(i * 1000 + 100),
  `<p>${"내용".repeat(200)} <a href="p.md">링크</a></p>\n`,
  mark(i * 1000 + 600),
  `<ul><li><span data-task="${i * 1000 + 602}:0"></span>할 일</li></ul>\n`,
  mark(i * 1000 + 700),
  `<table><tbody><tr><td>값 ${i}</td></tr></tbody></table>\n`,
  mark(i * 1000 + 800),
  `<p><img src="https://example.invalid/${i}"></p>\n`,
])
  .flat()
  .join("");
afterEach(cleanup);

test("a compact note with many blocks keeps every title but only installs nearby controls", () => {
  const html = body.slice(0, body.indexOf(mark(64_000)));
  expect(html.length).toBeLessThan(96 * 1024);
  const result = { html, mermaid: [] };
  for (let n = 0; n < 2; n++) {
    const view = render(<RenderedPreview result={result} callouts onTask={() => true} />);
    const root = view.container;
    expect(root.querySelectorAll("h2")).toHaveLength(64);
    expect(root.querySelectorAll("table").length).toBeLessThan(32);
    expect(root.querySelector("input")).toBeEnabled();
    expect(root.querySelector("[data-resting]")?.textContent).toContain("내용");
    expect(root.querySelector("img, a[href]")).toBeNull();
    view.unmount();
  }
});

test("a nested source mark among ordinary sections keeps its own selection boundary", () => {
  const nested = mark(280700) + "<table><tbody><tr><td>" + mark(280705) + "inside</td></tr></tbody></table>";
  const html = body.replace(mark(280700), nested);
  expect(sections({ html, mermaid: [] }) === null).toBe(true);
});

test("only the database code class needs the full document when the language name occurs in a note", () => {
  const layout = (code: string) => sections({ html: body.replace("내용", code), mermaid: [] });
  for (const sample of [
    "language-devbox-db",
    "<code>language-devbox-db</code>",
    '<code class="language-devbox-db-extra">example</code>',
    '<code class="language-css" title="a > language-devbox-db">.language-devbox-db {}</code>',
  ])
    expect(layout(sample)).not.toBeNull();
  for (const classes of ["language-txt language-devbox-db", "language-devbox-db&nbsp;more"]) {
    const db = `<pre><code title="a > b" class="${classes}">definition</code></pre>`;
    expect(sections({ html: body.replace(/<p>.*?<\/p>/, db), mermaid: [] }) === null).toBe(true);
  }
});

const graph = "graph TD; A-->B";
const diagram = { source: "```mermaid\n" + graph + "\n```", html: '<div class="mermaid-block" data-idx="0"></div>' };
const compact = (edge: { source: string; html: string }, first = false) => {
  const paragraphs = Array.from({ length: 144 }, (_, i) => {
    const source = String(i).padStart(90, "가");
    return { source, html: `<p>${source}</p>` };
  });
  const rows = first ? [edge, ...paragraphs] : [...paragraphs, edge];
  const source = rows.map((row) => row.source).join("\n\n");
  let at = 0;
  const html = rows
    .map((row) => {
      const marker = mark(at);
      at += row.source.length + 2;
      return marker + row.html + "\n";
    })
    .join("");
  expect(html.length).toBeGreaterThan(16 * 1024);
  expect(html.length).toBeLessThan(96 * 1024);
  return { source, html };
};

test.each<{ name: string; source: string; html: string; first?: boolean }>([
  { name: "final diagram", ...diagram },
  { name: "leading diagram", ...diagram, first: true },
  { name: "image", source: "![ ](a.png)", html: '<p><img alt=" " src="data:image/png;base64,AAAA"></p>' },
  { name: "rule", source: "***", html: "<hr>" },
])("selecting the page includes a resting $name at the source boundary", (edge) => {
  const { source, html } = compact(edge, edge.first);
  const doc = linesOf(source);
  let blocks!: ReadBlock[];
  let show!: (at: number) => void;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [graph] }}
      callouts
      onDrawn={(rows, prepare) => {
        blocks = rows;
        show = prepare!;
        if (edge.first) show(doc.length);
      }}
    />,
  );
  const root = view.getByRole("region");
  const resting = root.querySelector(`[data-reading-section="${edge.first ? 0 : 4}"][data-resting]`)!;
  expect(resting).not.toBeNull();
  const selection = window.getSelection()!;
  const range = document.createRange();
  range.selectNodeContents(root);
  selection.removeAllRanges();
  selection.addRange(range);
  try {
    const picked = pickedBlocks(root, blocks, doc);
    expect(picked.length).toBe(doc.length);
    expect(picked).toBe(source);
    range.selectNodeContents(resting);
    if (!edge.first) {
      expect(pickedBlocks(root, blocks, doc)).toBe(edge.source);
      const previous = resting.previousSibling!.lastChild!;
      range.setStart(previous, previous.textContent!.length - 1);
      range.setEnd(resting, 0);
    }
    act(() => show(edge.first ? 0 : doc.length));
    expect(resting).toHaveAttribute("data-resting");
    if (!edge.first) expect(pickedBlocks(root, blocks, doc)).toBe(source.split("\n\n").at(-2));
  } finally {
    selection.removeAllRanges();
  }
});

function lastBlock(markup: string) {
  const { html, source } = compact({ html: markup, source: markup });
  let go: ((at: number) => void) | undefined;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [] }}
      callouts
      tabIndex={0}
      onDrawn={(_, prepare) => {
        go = prepare;
      }}
    />,
  );
  const root = view.getByRole("region");
  const last = () => root.querySelector<HTMLElement>('[data-reading-section="4"]')!;
  const away = () => {
    root.focus();
    act(() => go?.(0));
    expect(last()).toHaveAttribute("data-resting");
  };
  const show = () => {
    act(() => go?.(source.length - 1));
    expect(last()).not.toHaveAttribute("data-resting");
  };
  expect(last()).toHaveAttribute("data-resting");
  return { last, away, show };
}

test("finding the end of resting code lets only selection endpoints grow without replacing their text", () => {
  const code = "    " + "가나다라 ".repeat(500) + "변수끝\n";
  const edge = { source: "~~~\n" + code + "~~~", html: `<pre><code>${code}</code></pre>` };
  const { source, html } = compact(edge);
  const selection = window.getSelection()!;
  vi.useFakeTimers({ toFake: ["requestAnimationFrame", "cancelAnimationFrame"] });
  try {
    let blocks!: ReadBlock[];
    const view = render(
      <RenderedPreview
        result={{ html, mermaid: [] }}
        callouts
        tabIndex={0}
        onDrawn={(rows) => {
          blocks = rows;
        }}
      />,
    );
    const root = view.getByRole("region");
    root.focus();
    const boxes = [...root.querySelectorAll<HTMLElement>("[data-reading-section]")];
    vi.spyOn(root, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 700, 480));
    boxes.forEach((box, i) => {
      vi.spyOn(box, "getBoundingClientRect").mockReturnValue(new DOMRect(0, i * 1200, 700, 1200));
    });
    const update = () => {
      document.dispatchEvent(new Event("selectionchange"));
      vi.advanceTimersToNextFrame();
    };
    const last = boxes.at(-1)!;
    const estimate = last.style.height;
    const text = last.firstChild as Text;
    const offset = code.indexOf("변수끝");
    selection.setBaseAndExtent(text, offset, text, offset + 3);
    update();
    expect(last).toHaveAttribute("data-selection-end");
    expect(last).toHaveAttribute("data-resting");
    expect(selection.anchorNode).toBe(text);
    expect(selection.toString()).toBe("변수끝");
    expect(pickedBlocks(root, blocks, linesOf(source))).toBe(edge.source);
    const earlier = boxes[2]!;
    selection.extend(earlier.firstChild!, 0);
    update();
    expect([...root.querySelectorAll("[data-selection-end]")]).toEqual([earlier, last]);
    expect(boxes[3]).toHaveAttribute("data-resting");
    selection.collapse(text, offset);
    update();
    expect(root.querySelector("[data-selection-end]")).toBeNull();
    expect(last.style.height).toBe(estimate);
    expect(root).toHaveFocus();
    expect(root.scrollTop).toBe(0);
    view.unmount();
  } finally {
    selection.removeAllRanges();
    vi.useRealTimers();
  }
});

test("resting code preserves leading blanks and tabs across a round trip", () => {
  const code = "    first\n\tchild\n        next & more\n";
  const { last, show, away } = lastBlock(`<pre><code>${code.replace("&", "&amp;")}</code></pre>`);
  expect(last().textContent).toBe(code);
  show();
  expect(last().querySelector("code")).toHaveTextContent("first");
  expect(last().querySelector("code")?.textContent).toBe(code);
  away();
  expect(last().textContent).toBe(code);
});

test("resting code in an ordinary quote keeps its own line ends and ignores markup padding", () => {
  const code = "    first\n\tchild\n \n";
  const { last, show, away } = lastBlock(`<blockquote>\n<pre><code>${code}</code></pre>\n</blockquote>`);
  expect(last().textContent).toBe(code);
  show();
  expect(last().querySelector("code")?.textContent).toBe(code);
  away();
  expect(last().textContent).toBe(code);
});

test("resting text between inline siblings keeps their separating space", () => {
  const { last } = lastBlock("<strong>첫</strong> <em>둘</em>");
  expect(last().textContent).toBe("첫 둘");
});

test("inline words following quoted code keep their separation when the section is at rest", () => {
  const { last, show, away } = lastBlock(
    "<blockquote>\n<pre><code>    x\n</code></pre>\n<p><strong>첫</strong> <em>둘</em></p>\n</blockquote>",
  );
  expect(last().textContent).toContain("첫 둘");
  show();
  expect(last().querySelector("p")).toHaveTextContent("첫 둘");
  away();
  expect(last().textContent).toContain("첫 둘");
});

test.each(["+", "-"])("a resting callout keeps the visible title and fold state (%s)", (fold) => {
  const { last, show, away } = lastBlock(
    `<blockquote><p>[!NOTE]${fold} <strong>제목</strong><br>숨긴 본문</p><p>줄 둘</p></blockquote>`,
  );
  const verify = (expanded: boolean) => {
    expect(last().textContent).toContain("제목");
    expect(last().textContent).not.toContain("[!NOTE]");
    expect(last().textContent?.includes("숨긴 본문")).toBe(expanded);
    expect(last().textContent?.includes("줄 둘")).toBe(expanded);
  };
  let expanded = fold === "+";
  verify(expanded);
  for (let i = 0; i < 2; i++) {
    show();
    const button = last().querySelector("button")!;
    expect(button).toHaveAttribute("aria-expanded", String(expanded));
    fireEvent.click(button);
    expanded = !expanded;
    away();
    verify(expanded);
  }
});

test("a resting nested callout decodes text once, preserves code and selects just its source", () => {
  const before = compact({ source: "앞", html: "<p>앞</p>" });
  const quote = "> [!NOTE]+ &amp;\n> > [!TIP]-\n> > 숨김\n>\n>     indent";
  const after = "뒤";
  const source = [before.source, quote, after].join("\n\n");
  const at = before.source.length + 2;
  const html =
    before.html +
    mark(at) +
    "<blockquote>\n<p>[!NOTE]+ &amp;amp;</p>\n<blockquote><p>[!TIP]-<br>숨김</p></blockquote>" +
    "<pre><code>    indent\n</code></pre>\n</blockquote>\n" +
    mark(at + quote.length + 2) +
    "<p>뒤</p>";
  let blocks!: ReadBlock[];
  let show!: (at: number) => void;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [] }}
      callouts
      tabIndex={0}
      onDrawn={(rows, prepare) => {
        blocks = rows;
        show = prepare!;
      }}
    />,
  );
  const root = view.getByRole("region");
  const last = root.querySelector<HTMLElement>('[data-reading-section="4"]')!;
  const selection = window.getSelection()!;
  const pick = (word: string) => {
    const walk = document.createTreeWalker(last, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) {
      const index = walk.currentNode.textContent!.indexOf(word);
      if (index < 0) continue;
      selection.setBaseAndExtent(walk.currentNode, index, walk.currentNode, index + word.length);
      try {
        return pickedBlocks(root, blocks, linesOf(source));
      } finally {
        selection.removeAllRanges();
      }
    }
    throw new Error("Expected visible text");
  };
  for (const expanded of [false, true]) {
    expect(last).toHaveAttribute("data-resting");
    expect(last.querySelector("blockquote, button, svg")).toBeNull();
    expect(last.textContent?.includes("숨김")).toBe(expanded);
    expect(pick("앞")).toBe("앞");
    expect(pick("&amp;")).toBe(quote);
    expect(pick("팁")).toBe(quote);
    expect(pick("    indent")).toBe(quote);
    expect(pick("뒤")).toBe(after);
    act(() => show(at));
    const buttons = last.querySelectorAll("button");
    expect(buttons[1]).toHaveAttribute("aria-expanded", String(expanded));
    fireEvent.click(buttons[expanded ? 0 : 1]!);
    root.focus();
    act(() => show(0));
  }
  expect(last.textContent).toBe("앞\n&amp;\n뒤");
  expect(pick("뒤")).toBe(after);
});

test("a resting plain quote and an unfolded callout are distinguished without adding a tab stop", () => {
  const { last } = lastBlock(
    "<blockquote><p>[!TIP]<strong>붙인 제목</strong></p></blockquote>" +
      "<blockquote><p>[!NOTE]<br>본문</p></blockquote>",
  );
  expect(last()).not.toHaveAttribute("tabindex");
  expect(last().textContent).toContain("[!TIP]붙인 제목");
  expect(last().textContent).toContain("안내\n본문");
});

test("the first visible callout acquires a keyboard stop when retired and a fresh reader uses its default", () => {
  const html = "<blockquote><p>[!TIP]- 제목<br>내용</p></blockquote>";
  const note = compact({ source: "> [!TIP]- 제목\n> 내용", html }, true);
  const result = { html: note.html, mermaid: [] };
  let show!: (at: number) => void;
  const draw = (last: boolean) =>
    render(
      <RenderedPreview
        result={result}
        callouts
        tabIndex={0}
        onDrawn={(_, prepare) => {
          show = prepare!;
          if (last) show(note.source.length);
        }}
      />,
    );
  const view = draw(false);
  fireEvent.click(view.getByRole("button"));
  view.getByRole("region").focus();
  act(() => show(note.source.length));
  const first = view.container.querySelector<HTMLElement>('[data-reading-section="0"]')!;
  expect(first).toHaveAttribute("data-resting");
  expect(first).toHaveTextContent("내용");
  first.focus();
  expect(view.getByRole("button")).toHaveFocus();
  expect(view.getByRole("button")).toHaveAttribute("aria-expanded", "true");
  view.unmount();
  const fresh = draw(true);
  const defaultFirst = fresh.container.querySelector('[data-reading-section="0"]')!;
  expect(defaultFirst).toHaveAttribute("data-resting");
  expect(defaultFirst).toHaveTextContent("제목");
  expect(defaultFirst).not.toHaveTextContent("내용");
});

test("scrolling away and back keeps native details closed or open as the reader left them", () => {
  const markup = "<details><summary>제목</summary>숨긴 본문</details>";
  const { html } = compact({ html: markup, source: markup }, true);
  let show: ((at: number) => void) | undefined;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [] }}
      callouts
      tabIndex={0}
      onDrawn={(_, prepare) => {
        show = prepare;
      }}
    />,
  );
  const root = view.getByRole("region");
  for (const open of [true, false]) {
    const details = root.querySelector("details")!;
    fireEvent.click(details.querySelector("summary")!);
    expect(details.open).toBe(open);
    root.focus();
    act(() => show?.(14_000));
    if (!open) expect(root.querySelector("[data-resting]")?.textContent ?? "").not.toContain("숨긴 본문");
    act(() => show?.(0));
    expect(root.querySelector("details")?.open).toBe(open);
  }
});

test("a large reader materializes the requested section and frees off-screen bodies", () => {
  const onTask = vi.fn(() => true);
  let blocks: ReadBlock[] = [];
  let show: ((at: number) => void) | undefined;
  const onDrawn = (now: ReadBlock[], prepare?: (at: number) => void) => {
    blocks = now;
    show = prepare;
  };
  const view = render(
    <RenderedPreview result={{ html: body, mermaid: [] }} onTask={onTask} callouts onDrawn={onDrawn} tabIndex={0} />,
  );
  const root = view.container;
  const tables = () => root.querySelectorAll("table");
  expect(root.querySelectorAll("h2")).toHaveLength(count);
  expect(root.querySelector("input")).toBeEnabled();
  expect(tables().length).toBeLessThan(count / 2);
  expect(show).toBeDefined();
  const goto = (index: number) => act(() => show!(index * 1000 + 702));
  goto(count - 1);
  expect(root.querySelectorAll("h2")).toHaveLength(count);
  expect(tables().item(tables().length - 1)).toHaveTextContent("값 299");
  expect(blocks.some((b) => b.at === 299700 && b.element.isConnected)).toBe(true);
  expect(root.querySelector("img")).toBeNull();
  expect(root.querySelector("a[href]")).toBeNull();
  const box = root.querySelector<HTMLInputElement>('input[data-task="299602"]')!;
  fireEvent.click(box);
  expect(onTask).toHaveBeenCalledWith(299602, true);
  goto(0);
  expect(box.isConnected).toBe(false);
  goto(count - 1);
  expect(root.querySelector('input[data-task="299602"]')).toBeChecked();
  const focused = root.querySelector<HTMLInputElement>('input[data-task="299602"]')!;
  focused.focus();
  goto(0);
  expect(focused).toHaveFocus();
  focused.blur();
  goto(90);
  expect(focused.isConnected).toBe(false);
  view.unmount();
  expect(root.childNodes.length).toBe(0);
  // The former reader can still be held by a late resize or a pending diagram.
  show!(200_000);
  expect(blocks).toHaveLength(0);
});

test("a nested HTML region is never cut at an inner source mark", () => {
  const view = render(
    <RenderedPreview result={{ html: "<blockquote>" + body + "</blockquote>", mermaid: [] }} callouts tabIndex={0} />,
  );
  expect(view.container.querySelectorAll("blockquote")).toHaveLength(1);
  expect(view.container.querySelectorAll("blockquote h2")).toHaveLength(count);
  expect(view.container.querySelector("img")).toBeNull();
});

test("a selection spanning an entire window keeps its endpoints when scrolling away", () => {
  let show!: (at: number) => void;
  const view = render(
    <RenderedPreview
      result={{ html: body, mermaid: [] }}
      callouts
      onDrawn={(_, prepare) => {
        show = prepare!;
      }}
    />,
  );
  const headings = view.container.querySelectorAll("h2");
  const from = headings.item(100).firstChild!;
  const to = headings.item(140).firstChild!;
  const range = document.createRange();
  range.setStart(from, 0);
  range.setEnd(to, 3);
  const selection = window.getSelection()!;
  selection.removeAllRanges();
  selection.addRange(range);
  try {
    act(() => show(120_700));
    act(() => show(299_700));
    expect(selection.anchorNode).toBe(from);
    expect(selection.focusNode).toBe(to);
  } finally {
    selection.removeAllRanges();
  }
});

test("extending a selection through the note retires sections between its endpoints", () => {
  const paragraphs = Array.from({ length: 432 }, (_, i) => `문단 ${i} ${"글".repeat(100)}`);
  const doc = linesOf(paragraphs.join("\n\n"));
  const position = (n: number) => doc.line(n * 2 + 1).from;
  const html = paragraphs.map((p, n) => mark(position(n)) + `<p>${p}</p>\n`).join("");
  let blocks: ReadBlock[] = [];
  let show!: (at: number) => void;
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [] }}
      callouts
      onDrawn={(rows, prepare) => {
        blocks = rows;
        show = prepare!;
      }}
    />,
  );
  const root = view.getByRole("region");
  const first = root.querySelector("p")!.firstChild!;
  const selection = window.getSelection()!;
  try {
    // Extend to the last paragraph already on screen, then bring in the next two sections.
    for (let n = 72; n < paragraphs.length; n += 72) {
      const last = view.getByText(paragraphs[n - 1]!).firstChild!;
      selection.setBaseAndExtent(first, 0, last, last.textContent!.length);
      act(() => show(position(n)));
      expect(selection.anchorNode).toBe(first);
      expect(selection.focusNode).toBe(last);
      expect(root.querySelectorAll("[data-reading-section]:not([data-resting])").length).toBeLessThanOrEqual(4);
      expect(pickedBlocks(root, blocks, doc) === paragraphs.slice(0, n).join("\n\n")).toBe(true);
    }
  } finally {
    selection.removeAllRanges();
  }
});

test("off-screen paragraphs keep their text and selection resolves to the original source", () => {
  const paragraphs = Array.from({ length: 400 }, (_, i) => `줄 ${i} & **${"나".repeat(250)}**`);
  const doc = linesOf(paragraphs.join("\n\n"));
  const html = paragraphs
    .map(
      (line, i) => mark(doc.line(i * 2 + 1).from) + "<p>" + line.replace("&", "&amp;").replaceAll("**", "") + "</p>\n",
    )
    .join("");
  let blocks: ReadBlock[] = [];
  const view = render(
    <RenderedPreview
      result={{ html, mermaid: [] }}
      callouts
      onDrawn={(rows) => {
        blocks = rows;
      }}
    />,
  );
  const root = view.container;
  expect(root.querySelector("[data-resting]")).not.toBeNull();
  expect(root.querySelectorAll('[data-resting][tabindex="0"]')).toHaveLength(0);
  const selection = window.getSelection()!;
  const range = document.createRange();
  range.selectNodeContents(root);
  selection.removeAllRanges();
  selection.addRange(range);
  expect(pickedBlocks(root, blocks, doc).length).toBe(doc.length);
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let node: Node | null;
  const word = "줄 399 &";
  while ((node = walk.nextNode()) && !node.textContent?.includes(word));
  expect(node).toBeTruthy();
  const first = node!.textContent!.indexOf(word);
  range.setStart(node!, first);
  range.setEnd(node!, first + word.length);
  expect(pickedBlocks(root, blocks, doc)).toBe(paragraphs.at(-1));
  selection.removeAllRanges();
});

test("only resting sections with potential controls enter keyboard navigation", () => {
  const html = Array.from({ length: 360 }, (_, i) => {
    if (i === 315) return mark(i * 500) + "<blockquote>\n<p>[!NOTE]- 제목\n내용</p>\n</blockquote>";
    const extra =
      i === 100 ? '<a href="local.md">다음 노트</a>' : i === 202 ? '<span data-task="10000:0"></span>할 일' : "";
    return mark(i * 500) + "<p>" + "평문".repeat(160) + extra + "</p>";
  }).join("");
  const view = render(<RenderedPreview result={{ html, mermaid: [] }} callouts onTask={() => true} />);
  const stops = view.container.querySelectorAll<HTMLElement>('[data-resting][tabindex="0"]');
  expect(stops).toHaveLength(3);
  stops[0]!.focus();
  expect(document.activeElement?.tagName).toBe("A");
  stops[1]!.focus();
  expect(document.activeElement?.tagName).toBe("INPUT");
  stops[2]!.focus();
  expect(document.activeElement).toHaveAttribute("aria-label", "펴기");
});

test("backward focus expands a resting section and reaches its last available control", () => {
  const view = render(<RenderedPreview result={{ html: body, mermaid: [] }} callouts onTask={() => true} />);
  const resting = view.container.querySelectorAll<HTMLElement>("[data-resting]");
  const section = resting[1]!;
  fireEvent.focusIn(section, { relatedTarget: resting[2]! });
  const controls = section.querySelectorAll("input[data-task]");
  expect(controls.length).toBeGreaterThan(0);
  expect(controls[controls.length - 1]).toHaveFocus();
});
