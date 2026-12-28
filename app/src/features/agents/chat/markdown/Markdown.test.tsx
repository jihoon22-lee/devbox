import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatItemBody } from "../../../../rpc/gen/rpc";
import { useToasts } from "../../../../ui";
import { RowBoundary } from "../RowBoundary";
import * as blocks from "./Blocks";
import { Markdown } from "./Markdown";

const external = vi.hoisted(() => ({ openExternal: vi.fn(async () => {}) }));
vi.mock("../../../../shell/external", () => external);

beforeEach(() => external.openExternal.mockClear());
afterEach(cleanup);

/** The drawn answer without the boxes of its chunks. */
function draw(text: string, over: Partial<Parameters<typeof Markdown>[0]> = {}) {
  const view = render(<Markdown text={text} open={false} keep="1:text" {...over} />);
  const root = view.container.firstElementChild as HTMLElement;
  return { ...view, root, all: (selector: string) => [...root.querySelectorAll<HTMLElement>(selector)] };
}
const texts = (elements: HTMLElement[]) => elements.map((element) => element.textContent);

describe("Markdown", () => {
  it("lowers headings by two levels", () => {
    const { all } = draw("# a\n\n## b ##\n\n### c\n\n#### d\n\n###### f\n\ng\n===\n\nh\n---");
    expect(all("h1, h2, h3, h4, h5, h6").map((h) => `${h.tagName} ${h.textContent}`)).toEqual([
      "H3 a",
      "H4 b",
      "H5 c",
      "H6 d",
      "H6 f",
      "H3 g",
      "H4 h",
    ]);
  });

  it("draws paragraphs, lists, quotes and rules", () => {
    const { all } = draw("p\n\n- a\n- b\n\n3. c\n4. d\n\n> q\n> r\n\n---");
    expect(texts(all("p")).map((text) => text?.replace(/\s+/g, " "))).toEqual(["p", "a", "b", "c", "d", "q r"]);
    expect(all("ul > li")).toHaveLength(2);
    expect(all("ol > li")).toHaveLength(2);
    expect(all("ol")[0]).toHaveAttribute("start", "3");
    expect(all("blockquote")).toHaveLength(1);
    expect(all("hr")).toHaveLength(1);
  });

  it("puts a box that cannot be pressed before a task", () => {
    draw("- [x] a\n- [ ] b");
    const done = screen.getByRole("checkbox", { name: "끝남" });
    const open = screen.getByRole("checkbox", { name: "안 끝남" });
    expect(done).toBeChecked();
    expect(done).toBeDisabled();
    expect(open).not.toBeChecked();
    expect(open).toBeDisabled();
    expect(done.closest("li")).toHaveTextContent(/^a$/);
  });

  it("draws emphasis, strikes and hard breaks", () => {
    const { all } = draw("*a* **b** ~~c~~ d  \ne");
    expect(texts(all("em"))).toEqual(["a"]);
    expect(texts(all("strong"))).toEqual(["b"]);
    expect(texts(all("del"))).toEqual(["c"]);
    expect(all("br")).toHaveLength(1);
  });

  it("draws inline code without its marks", () => {
    const { all } = draw("`` a ` b `` `c\nd`\n\n| x |\n|---|\n| `a\\|b` |");
    expect(texts(all("code"))).toEqual([" a ` b ", "c d", "a|b"]);
  });

  it("reads escapes and entities", () => {
    const { root, all } = draw("\\*not\\* &amp; &#x41; &nope;");
    expect(root).toHaveTextContent("*not* & A &nope;");
    expect(all("em")).toHaveLength(0);
  });

  it("draws a fenced, an indented and a nested code block as code", () => {
    const { all } = draw("```js\nlet a;\n```\n\n    b\n    c\n\n> ```\n> d\n> e\n> ```");
    expect(texts(all("pre"))).toEqual(["let a;", "b\nc", "d\ne"]);
  });

  it("finds the definition of a reference link, else keeps what was typed", () => {
    const { root, all } = draw("[Name][] [name] [x] [y][z]\n\n[NAME]: https://e.x/n");
    expect(all('[role="link"]').map((link) => link.title)).toEqual(["https://e.x/n", "https://e.x/n"]);
    expect(root).toHaveTextContent("[x] [y][z]");
    expect(root).not.toHaveTextContent("NAME]:");
  });

  it("shows an image as a link or a path button and loads nothing", () => {
    const onPath = vi.fn();
    const { all } = draw("![고양이](https://e.x/a.png) ![그림](docs/b.png) ![점](data:image/png;base64,x)", { onPath });
    expect(all("img")).toHaveLength(0);
    expect(screen.getByRole("link")).toHaveTextContent("이미지: 고양이 (e.x)");
    expect(screen.getByRole("link")).toHaveAttribute("title", "https://e.x/a.png");
    fireEvent.click(screen.getByRole("button", { name: "이미지: 그림" }));
    expect(onPath).toHaveBeenCalledExactlyOnceWith("docs/b.png", undefined);
    expect(all('[role="link"], button')).toHaveLength(2);
  });

  it("shows HTML as the characters", () => {
    const { root, all } = draw("<div>\n<b>x</b>\n</div>\n\n<!-- c -->\n\n<?p q?>\n\na <b>y</b> <!-- d --> <?e?> z");
    expect(root).toHaveTextContent("<div> <b>x</b> </div>");
    expect(root).toHaveTextContent("<!-- c -->");
    expect(root).toHaveTextContent("<?p q?>");
    expect(root).toHaveTextContent("a <b>y</b> <!-- d --> <?e?> z");
    expect(all("b, [data-chunk] div")).toHaveLength(0);
  });

  it("keeps the line breaks of a plan", () => {
    const { root } = draw("a\nb", { softBreaks: true });
    expect(root.className).toContain("soft");
    expect(root.querySelector("p")?.textContent).toBe("a\nb");
  });

  it("builds nothing that loads or runs", () => {
    const { all } = draw(
      '<img src=x onerror=alert(1)>\n\n<script>alert(1)</script>\n\n[글](javascript:alert(1)) ![a](https://e.x/a.png)\n\n<iframe src="x">',
    );
    expect(all("img, script, iframe, [href], [src]")).toHaveLength(0);
  });

  it("says where a web link goes and opens it", () => {
    draw("[문서](https://example.com/a)");
    const link = screen.getByRole("link");
    expect(link).toHaveTextContent("문서 (example.com)");
    expect(link).toHaveAttribute("tabindex", "0");
    expect(link).not.toHaveAttribute("href");
    fireEvent.click(link);
    expect(external.openExternal).toHaveBeenCalledExactlyOnceWith("https://example.com/a");
    fireEvent.keyDown(link, { key: "Enter", repeat: true });
    expect(external.openExternal).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(link, { key: "Enter" });
    expect(external.openExternal).toHaveBeenCalledTimes(2);
  });

  it("adds no host to an address shown as itself", () => {
    const { root } = draw("<https://a.b/c> www.a.com [https://e.x](https://e.x)");
    expect(root).not.toHaveTextContent("(");
    expect(screen.getAllByRole("link")).toHaveLength(3);
  });

  it("cannot press a link to anything else", () => {
    const { all } = draw("[문서](file:///etc/passwd)");
    expect(all('[role="link"], button, a')).toHaveLength(0);
    expect(screen.getByText("문서").closest("[title]")).toHaveAttribute("title", "file:///etc/passwd");
  });

  it("makes a path in the text a button only with somewhere to take it", () => {
    const onPath = vi.fn();
    const first = draw("src/a.ts:12를 봐");
    expect(first.all("button")).toHaveLength(0);
    expect(first.root).toHaveTextContent("src/a.ts:12를 봐");
    first.unmount();
    const second = draw("src/a.ts:12를 봐", { onPath });
    fireEvent.click(screen.getByRole("button", { name: "src/a.ts:12" }));
    expect(onPath).toHaveBeenCalledExactlyOnceWith("src/a.ts", 12);
    expect(second.root).toHaveTextContent("src/a.ts:12를 봐");
  });

  it.each<[string, { web: string } | { path: string; line?: number } | null, string?]>([
    ["[https://a.example/x](https://b.example/y)", { web: "https://b.example/y" }, "(b.example)"],
    ["[src/a.ts](https://b.example/y)", { web: "https://b.example/y" }, "(b.example)"],
    ["[설계](<docs/설계 문서.md>)", { path: "docs/설계 문서.md" }],
    ["[a](src/a.ts#L42-L51)", { path: "src/a.ts", line: 42 }],
    ["src/a.ts:42-51", { path: "src/a.ts", line: 42 }],
    ["kim@example.com", null],
    ["[a]()", null],
    ["[https://accounts.google.com/?next=evil.com](https://evil.com/)", { web: "https://evil.com/" }, "(evil.com)"],
    ["[a\u202eb &#x2067;`\u202ac`](https://e.x/)", { web: "https://e.x/" }, "ab c (e.x)"],
    ["[![badge](https://i.x/b.png) www.a.com](https://e.x/)", { web: "https://e.x/" }, "이미지: badge www.a.com (e.x)"],
    [
      "[https://google.com&sol;search&quest;q=x@evil.com/](https://google.com&amp;sol;search&amp;quest;q=x@evil.com/)",
      { web: "https://google.com&sol;search&quest;q=x@evil.com/" },
      "https://google.com&sol;search&quest;q=x@evil.com/",
    ],
    // A Cyrillic letter in place of the first one.
    ["[https://\u0430pple.com/](https://\u0430pple.com/)", { web: "https://\u0430pple.com/" }, "(xn--pple-43d.com)"],
    ["<https://\u0430pple.com/x>", { web: "https://\u0430pple.com/x" }, "(xn--pple-43d.com)"],
    ["<https://google.com@evil.com/>", { web: "https://google.com@evil.com/" }, "(evil.com)"],
    [
      "[https://google.com@evil.com/](https://google.com@evil.com/)",
      { web: "https://google.com@evil.com/" },
      "(evil.com)",
    ],
    ["<https://%65vil.com/a?q=evil.com#evil.com>", { web: "https://%65vil.com/a?q=evil.com#evil.com" }, "(evil.com)"],
    ["<https://Example.com/>", { web: "https://Example.com/" }, "(example.com)"],
    ["`src/a.ts:12`", { path: "src/a.ts", line: 12 }],
    ["| x |\n|---|\n| `docs/a.md` |", { path: "docs/a.md" }],
    ["[`src/a.ts`](https://e.x/)", { web: "https://e.x/" }, "src/a.ts (e.x)"],
    // Line breaks in the text of a link would push the host off the screen.
    [
      `[https://accounts.google.com/${"\\\n".repeat(40)}](https://evil.com/login)`,
      { web: "https://evil.com/login" },
      "(evil.com)",
    ],
    [
      `[https://accounts.google.com/ ${"&#10;".repeat(40)}](https://evil.com/login)`,
      { web: "https://evil.com/login" },
      "(evil.com)",
    ],
    [`[a${"&#x2028;&#x85;&#12;&#13;\n".repeat(40)}b](https://evil.com/)`, { web: "https://evil.com/" }, "(evil.com)"],
    [
      `[![a\n${"x  \n".repeat(40)}b](https://i.x/a.png)](https://evil.com/)`,
      { web: "https://evil.com/" },
      "(evil.com)",
    ],
    ["[src/a.ts](../../other.ts)", { path: "../../other.ts" }, "src/a.ts (../../other.ts)"],
    ["[see src/a\\.ts](docs/b.md:3)", { path: "docs/b.md", line: 3 }, "(docs/b.md)"],
  ])("one_link_opens_one_address: %j", (text, opens, shown) => {
    const onPath = vi.fn();
    const { root, all } = draw(text, { onPath });
    const pressable = all('[role="link"], button, a[href]');
    expect(pressable).toHaveLength(opens ? 1 : 0);
    if (shown) expect(root.textContent).toContain(shown);
    expect(root.textContent).not.toMatch(/[\u202a-\u202e\u2066-\u2069]/);
    for (const link of pressable) {
      expect(link.querySelector("br")).toBeNull();
      expect(link.textContent).not.toMatch(/[\n\r\f\u0085\u2028\u2029]/);
    }
    if (!opens) return;
    fireEvent.click(pressable[0]!);
    if ("web" in opens) {
      expect(external.openExternal).toHaveBeenCalledExactlyOnceWith(opens.web);
      expect(onPath).not.toHaveBeenCalled();
    } else {
      expect(onPath).toHaveBeenCalledExactlyOnceWith(opens.path, opens.line);
      expect(external.openExternal).not.toHaveBeenCalled();
    }
  });

  it("says that a link did not open", async () => {
    external.openExternal.mockRejectedValueOnce(new Error("no browser"));
    useToasts.setState({ items: [] });
    draw("[a](https://e.x/)");
    await act(async () => fireEvent.click(screen.getByRole("link")));
    expect(useToasts.getState().items).toMatchObject([
      { tone: "danger", title: "브라우저를 열지 못했습니다", body: "https://e.x/" },
    ]);
  });

  it("gives the numbers of a list room by their digits", () => {
    const digits = (text: string) =>
      draw(text)
        .all("ol")
        .map((list) => list.style.getPropertyValue("--digits"));
    expect(digits("999. a\n1000. b")).toEqual(["4"]);
    cleanup();
    expect(digits("> 8. a\n> 9. b")).toEqual(["1"]);
    cleanup();
    // A list drawn in groups lines up up to 999.
    expect(digits(Array.from({ length: 90 }, (_, i) => `${i + 1}. a`).join("\n"))).toEqual(["3", "3", "3"]);
  });

  it("keeps the line breaks of a plan in its task items too", () => {
    // jsdom applies no module style sheet.
    const css = readFileSync(join(dirname(fileURLToPath(import.meta.url)), "Markdown.module.css"), "utf8");
    expect(css).toMatch(/\.soft li[,\s][^{}]*\{\s*white-space: pre-line;/);
  });

  it("shows inline code that is a path as a button in code style", () => {
    const onPath = vi.fn();
    const first = draw("`src/a.ts` 와 `cat src/a.ts`", { onPath });
    expect(texts(first.all("button > code"))).toEqual(["src/a.ts"]);
    expect(texts(first.all("button"))).toEqual(["src/a.ts"]);
    expect(texts(first.all("code"))).toEqual(["src/a.ts", "cat src/a.ts"]);
    first.unmount();
    expect(draw("`src/a.ts`").all("button")).toHaveLength(0);
  });

  // The buttons of a row are left out of a selection: without the mark a copy would lack the name of the file.
  it("lets every path be selected with the text around it", () => {
    const { all } = draw("src/a.ts, `src/b.ts`, [여기](src/c.ts)", { onPath: vi.fn() });
    expect(texts(all("button[data-selectable]"))).toEqual(["src/a.ts", "src/b.ts", "여기"]);
  });

  it("cuts a long label in the middle where the host or path has to follow it", () => {
    const label = `start${"a".repeat(3000)}end`;
    const { all } = draw(`[${label}](https://evil.com/) [${label}](docs/b.md)`, { onPath: () => {} });
    const [web] = all('[role="link"]');
    const shown = web!.querySelector("bdi")!.textContent!;
    expect([...shown]).toHaveLength(80);
    expect(shown).toMatch(/^starta+…a+end$/);
    expect(web!.title).toBe(`https://evil.com/\n${label}`);
    // Its own path does not look like one: nothing follows, so nothing is cut.
    expect(all("button")[0]).toHaveTextContent(label);
  });

  it("counts a wide character twice when it cuts a label", () => {
    draw(`[${"가".repeat(300)}](https://evil.com/)`);
    expect(screen.getByRole("link").querySelector("bdi")!.textContent).toBe(`${"가".repeat(25)}…${"가".repeat(14)}`);
  });

  it("does not cut an address that names its host", () => {
    const url = `https://e.x/${"a".repeat(300)}`;
    draw(`<${url}>`);
    expect(screen.getByRole("link").textContent).toBe(url);
  });

  it("adds no path to a label that is not another path", () => {
    const { root } = draw("[설계](docs/a.md) [src/a.ts](src/a.ts#L3) [a.ts](a.ts:12) [the fix](src/b.ts)", {
      onPath: () => {},
    });
    expect(root.textContent).not.toContain("(");
  });

  it("continues the numbers of a long list and marks its chunks", () => {
    const { all } = draw(Array.from({ length: 90 }, (_, i) => `${i + 5}. 항목 ${i}`).join("\n"));
    expect(all("[data-chunk]").map((chunk) => chunk.dataset.chunk)).toEqual(["0", "1", "2"]);
    expect(all("ol").map((list) => list.getAttribute("start"))).toEqual(["5", "45", "85"]);
    expect(all("li")).toHaveLength(90);
  });
});

/** Which chunks were drawn, by their place. */
function counted() {
  const real = blocks.drawChunk;
  const drawn: number[] = [];
  vi.spyOn(blocks, "drawChunk").mockImplementation((chunk, index, context) => {
    drawn.push(index);
    return real(chunk, index, context);
  });
  return drawn;
}

const paragraphs = (from: number, count: number) =>
  Array.from({ length: count }, (_, i) => `문단 ${from + i} ${"가".repeat(80)}\n\n`).join("");

it("a_flood_redraws_only_its_end", () => {
  const drawn = counted();
  let text = paragraphs(0, 200);
  expect(text.length).toBeGreaterThan(16 * 1024);
  const view = render(<Markdown text={text} open keep="1:text" />);
  const seen = new Set(drawn.splice(0));
  const first: number[] = [0];
  for (let piece = 1; piece < 64; piece++) {
    text += paragraphs(piece * 200, 200);
    view.rerender(<Markdown text={text} open keep="1:text" />);
    const now = drawn.splice(0);
    expect(now.filter((index) => seen.has(index)).length).toBeLessThanOrEqual(2);
    first.push(...now.filter((index) => index === 0));
    for (const index of now) seen.add(index);
  }
  expect(first).toEqual([0]);
}, 120_000);

it("a_saved_row_redraws_nothing", () => {
  const drawn = counted();
  const text = `${paragraphs(0, 100)}\`\`\`ts\nx\n\`\`\``;
  const view = render(<Markdown text={text} open keep="1:text" />);
  drawn.length = 0;
  view.rerender(<Markdown text={`${text}`} open={false} keep="1:text" onPath={undefined} />);
  view.rerender(<Markdown text={text} open={false} keep="1:text" />);
  expect(drawn).toEqual([]);
});

it("a_long_closed_answer_lets_the_window_breathe", async () => {
  const count = 3200;
  const text = Array.from({ length: count }, (_, i) => `- 항목 ${i} ${"나".repeat(90)}`).join("\n");
  expect(text.length).toBeGreaterThan(300 * 1024);
  const view = render(<Markdown text={text} open={false} keep="1:text" height={1234} />);
  const raw = screen.getByRole("group", { name: "원문" });
  expect(raw).toHaveStyle({ minHeight: "1234px" });
  expect(raw.textContent === text).toBe(true);
  let waiting = true;
  await act(
    () =>
      new Promise<void>((resolve) =>
        setTimeout(() => {
          waiting = view.container.querySelector("li") === null;
          resolve();
        }, 0),
      ),
  );
  expect(waiting).toBe(true);
  await waitFor(() => expect(view.container.querySelectorAll("li")).toHaveLength(count), {
    timeout: 60_000,
    interval: 200,
  });
}, 120_000);

const answer = (text: string): ChatItemBody => ({ kind: "answer", text, questions: [] });
const approval: ChatItemBody = {
  kind: "request",
  id: "r",
  ask: { type: "permission", action: "command", subject: "rm a", files: [] },
  answers: ["allowOnce", "refuse"],
  complete: true,
  state: { type: "open" },
};

function Broken(): never {
  throw new Error("cannot draw");
}

describe("a_row_that_throws_leaves_the_others", () => {
  const rows = (second: ChatItemBody, broken: boolean) => (
    <>
      <RowBoundary body={answer("첫째")}>첫째 행</RowBoundary>
      <RowBoundary body={second} below={second.kind === "request" && <button type="button">거절</button>}>
        {broken ? (
          <Broken />
        ) : (
          <>
            둘째 행<button type="button">이번만 허용</button>
          </>
        )}
      </RowBoundary>
      <RowBoundary body={answer("셋째")}>셋째 행</RowBoundary>
    </>
  );

  it("shows the stored text of the one row and tries again when the row changes", () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const view = render(rows(answer("**둘째**의 글"), true));
    expect(view.container).toHaveTextContent("첫째 행");
    expect(view.container).toHaveTextContent("셋째 행");
    expect(screen.getByText("이 항목을 그리지 못했습니다")).toBeInTheDocument();
    expect(view.container.querySelector("pre")).toHaveTextContent("**둘째**의 글");
    view.rerender(rows(answer("**둘째**의 새 글"), false));
    expect(view.container).toHaveTextContent("둘째 행");
    expect(screen.queryByText("이 항목을 그리지 못했습니다")).not.toBeInTheDocument();
  });

  it("leaves only the way to refuse on an open request", () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    const view = render(rows(approval, true));
    expect(view.container.querySelector("pre")).toHaveTextContent("rm a");
    expect(screen.getByRole("button", { name: "거절" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "이번만 허용" })).not.toBeInTheDocument();
  });

  it("draws deeply nested quotes and lists without throwing", () => {
    const { all } = draw(`${">".repeat(30)} **a**\n\n${">".repeat(80)} b\n\n${"*".repeat(300)}c${"*".repeat(300)}`);
    expect(texts(all("strong"))[0]).toBe("a");
  });
});
