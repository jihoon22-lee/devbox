import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { EditorState, Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView, runScopeHandlers, type ViewUpdate } from "@codemirror/view";
import { describe, expect, test, vi } from "vitest";
import { frontEnd } from "../markdown/front";
import { noteLanguage } from "../markdown/language";
import { outside, start, textStart } from "./caret";
import { editLayer } from "./index";
import { markRanges, renewed } from "./marks";
import { placed } from "./touch";

const AWKWARD = resolve(__dirname, "../../../../../crates/notes/tests/fixtures/awkward");
const files = readdirSync(AWKWARD).filter((name) => name.endsWith(".md"));
const textOf = (name: string) =>
  readFileSync(resolve(AWKWARD, name), "utf8")
    .replace(/^\uFEFF/, "")
    .replace(/\r\n?/g, "\n");
const language = await noteLanguage();

/** `¦` marks a cursor the user has put there, two of them a selection. Without one the note was just opened. */
function made(marked: string, readOnly = false): EditorState {
  const [head = "", middle = "", tail] = marked.split("¦");
  const doc = Text.of((head + middle + (tail ?? "")).split("\n"));
  const state = EditorState.create({
    doc,
    selection: { anchor: start(doc) },
    extensions: [language, placed, EditorState.readOnly.of(readOnly)],
  });
  ensureSyntaxTree(state, doc.length, 5000);
  if (!marked.includes("¦")) return state.update({}).state;
  const to = head.length + (tail === undefined ? 0 : middle.length);
  return state.update({ selection: { anchor: head.length, head: to } }).state;
}
const whole = (state: EditorState) => [{ from: 0, to: state.doc.length }];
const ranges = (state: EditorState) => markRanges(state, whole(state));

/** The note as it is seen: a dot, a box, the name of a callout, and nothing where a mark is hidden. */
function seen(marked: string): string {
  const state = made(marked);
  let text = "";
  let at = 0;
  const hidden = ranges(state).filter(({ value }) => value.spec.hidden);
  for (const { from, to, value } of hidden.sort((a, b) => a.from - b.from)) {
    const { widget } = value.spec;
    text += state.sliceDoc(at, from);
    if (widget)
      text +=
        "kind" in widget
          ? `◆${widget.named ? widget.kind.label : ""}`
          : "checked" in widget
            ? widget.checked
              ? "☑"
              : "☐"
            : "•";
    at = to;
  }
  return text + state.sliceDoc(at);
}
test.each(["caret", "search"])("a carried callout icon opens for a %s before the parser catches up", (kind) => {
  const state = made(`¦${"글\n\n".repeat(400)}> [!NOTE]- 참고\n> 본문`);
  const original = Decoration.set(ranges(state), true);
  let clock = 0;
  const now = vi.spyOn(Date, "now").mockImplementation(() => (clock += 30));
  try {
    const change = state.update({ changes: { from: 0, insert: "가" } });
    const at = change.newDoc.toString().indexOf("NOTE");
    const view = { viewport: { from: at - 4, to: change.newDoc.length } } as EditorView;
    const update = (drawn: DecorationSet, tr: typeof change) => {
      expect(syntaxTree(tr.state).length).toBeLessThan(view.viewport.from);
      return renewed(drawn, { view, state: tr.state, changes: tr.changes } as ViewUpdate, () => ranges(tr.state));
    };
    const icons = (set: DecorationSet) => {
      const found: string[] = [];
      set.between(at, at, (from, to, value) => {
        if (value.spec.widget) found.push(change.newDoc.sliceString(from, to));
      });
      return found;
    };
    const carried = update(original, change);
    expect(icons(carried)).toEqual(["[!NOTE]- "]);
    const selection = kind === "caret" ? { anchor: at + 1, head: at + 1 } : { anchor: at, head: at + 4 };
    const move = change.state.update({ selection, userEvent: kind === "caret" ? "select" : "select.search" });
    expect(move.newSelection.main.toJSON()).toEqual(selection);
    expect(icons(update(carried, move))).toEqual([]);
    expect(move.newDoc.toString()).toBe(`가${state.doc}`);
  } finally {
    now.mockRestore();
  }
});

/** The classes of the line that `text` is in, and its indentation. */
function lineLook(marked: string, text: string) {
  const state = made(marked);
  const line = state.doc.lineAt(state.doc.toString().indexOf(text));
  const found = ranges(state).filter(({ from, to, value }) => from === line.from && to === from && !value.spec.hidden);
  return found.map(({ value }) => [value.spec.class, value.spec.attributes?.style ?? ""].join(" ").trim()).join();
}

describe.each(files)("%s", (name) => {
  test("is drawn without hiding a line break, and code and front matter are left alone", () => {
    const state = made(textOf(name));
    const code: [number, number][] = [[0, frontEnd(state.doc) - 1]];
    syntaxTree(state).iterate({
      enter: (node) => {
        if (/^(FencedCode|CodeBlock|InlineCode)$/.test(node.name)) code.push([node.from, node.to]);
      },
    });
    for (const { from, to, value } of ranges(state)) {
      if (value.spec.hidden) expect(state.sliceDoc(from, to)).not.toContain("\n");
      // The marks of inline code may go, and those of an item or a quote around a fence; the code may not.
      if (from === to || value.spec.lead) continue;
      const inside = code.filter(([start, end]) => from > start && to < end);
      expect(inside, state.sliceDoc(from, to)).toEqual([]);
    }
  });

  test("no cursor stands inside a hidden mark", () => {
    const open = made(`¦${textOf(name)}`);
    for (let at = 0; at <= open.doc.length; at++) {
      const state = open.update({ selection: { anchor: at } }).state;
      const { from, to } = state.doc.lineAt(at);
      const around = markRanges(state, [{ from, to }]).filter((r) => r.value.spec.hidden && r.from < at && at < r.to);
      expect(around.map((r) => [at, r.from, r.to])).toEqual([]);
    }
  });
});

test.each([
  ["a heading", "# 제목 ##\n글", "제목\n글"],
  ["a heading just opened shows none of its marks", "## 제목", "제목"],
  ["the heading the cursor is on", "¦# 제목 ##\n글", "# 제목 ##\n글"],
  ["an underlined heading", "글¦\n\n제목\n===", "글\n\n제목\n==="],
  ["bold, italic, struck and code", "**가** *나* _다_ ~~라~~ `마`", "가 나 다 라 마"],
  ["only what the cursor touches", "**가**¦ *나* `마`", "**가** 나 마"],
  ["what is around the cursor", "글 ***가¦나*** 뒤", "글 ***가나*** 뒤"],
  ["what a selection touches", "**가** ¦*나* `마¦` **바**", "가 *나* `마` 바"],
  ["a link", '글 [이름](https://a.b "제목") 뒤', "글 이름 뒤"],
  ["a link over two lines", "글 [이름](\nhttps://a.b) 뒤", "글 이름\n 뒤"],
  ["a reference", "[이름][참조] [참조][] [참조]\n\n[참조]: b.md", "[이름][참조] [참조][] [참조]\n\n[참조]: b.md"],
  ["what only looks like a link", "배열[0]과 [중요] a[i][j] [중요][^1]", "배열[0]과 [중요] a[i][j] [중요][^1]"],
  ["a link that would leave nothing to see", "[](a.md) [ ](a.md)", "[](a.md) [ ](a.md)"],
  ["a link with a text that is not seen", "[\u200b](a.md) [**\u3164**](a.md)", "[\u200b](a.md) [\u3164](a.md)"],
  ["a wiki link with a name that is not seen", "[[노트|\u200b]] [[\u2060]]", "[[노트|\u200b]] [[\u2060]]"],
  ["wiki links", "[[노트]] [[노트|이름]] [[노트|]] ![[끼움]]", "노트 이름 노트 ![[끼움]]"],
  ["a wiki link in the text of a link", "[보통 [[안쪽]] 링크](x.md)", "보통 [[안쪽]] 링크"],
  ["an address as the text", "[https://e.com](b.md) [https://e.com][이름]", "https://e.com [https://e.com][이름]"],
  ["a wiki link in brackets", "[참고: [[노트]]] [[[노트]]][이름]", "[참고: 노트] [노트][이름]"],
  ["a citation", "답 [[1]](https://a.b)", "답 [1]"],
  ["items", "글¦\n\n- 가\n  * 나\n\t- 다\n\n+ 라", "글\n\n•가\n•나\n•다\n\n•라"],
  ["numbers stay", "글¦\n\n1. 가\n   - 나", "글\n\n1. 가\n•나"],
  ["tasks", "글¦\n\n- [ ] 가\n- [x] 나\n1. [X] 다", "글\n\n☐가\n☑나\n1. ☑다"],
  ["the dot stands while the cursor is at the text", "- ¦가", "•가"],
  ["the dash comes back inside its blanks", "-  ¦ 가", "-   가"],
  ["the box stands while the cursor is at the text", "- [ ] ¦가", "☐가"],
  ["the box opens behind its bracket", "- [ ]¦ 가", "- [ ] 가"],
  ["the blanks before a mark come back at their end", "- 가\n  ¦- 나", "•가\n  - 나"],
  ["the further lines of an item", "글¦\n\n- 가\n  나\n\n  다\n라", "글\n\n•가\n나\n\n다\n라"],
  ["code in an item", "글¦\n\n- 가\n\n  ```\n    나\n  ```", "글\n\n•가\n\n```\n  나\n```"],
  ["a quote", "글¦\n\n> 가\n>  나\n> > 다\n라", "글\n\n가\n 나\n다\n라"],
  ["a list in a quote", "글¦\n\n> - 가\n>   나\n>   - [ ] 다", "글\n\n•가\n나\n☐다"],
  ["the quote's line the cursor is on", "> 가¦\n> 나", "> 가\n나"],
  ["a rule", "글¦\n\n---\n- - -\n글", "글\n\n\n\n글"],
  ["escapes", "\\*별\\* \\# \\가", "*별* # \\가"],
  ["a table and a picture", "| **가** |\n| - |\n\n![**나**](a.png)", "| **가** |\n| - |\n\n![**나**](a.png)"],
  ["a callout", "글¦\n\n> [!NOTE] **다**\n> - 라", "글\n\n◆다\n•라"],
  ["a callout without a title, just opened", "> [!warning]-\n> 가", "◆주의\n가"],
  ["a callout whose word is not known", "글¦\n\n   >  [!모름]+\n라", "글\n\n◆모름\n라"],
  ["the first line of a callout that the cursor is on", "> [!NOTE]- 다¦\n> 라", "> [!NOTE]- 다\n라"],
  ["the other lines of a callout", "> [!NOTE]- 다\n> ¦라", "◆다\n> 라"],
  ["a callout in a quote and in an item", "글¦\n\n> > [!NOTE] 가\n\n- > [!TIP] 나", "글\n\n[!NOTE] 가\n\n•[!TIP] 나"],
  ["a quote that is no callout", "글¦\n\n> [!NOTE]글\n\n> [!] 글", "글\n\n[!NOTE]글\n\n[!] 글"],
  [
    "the app's own lines",
    "글¦\n<!-- devbox:summary:내-PC -->\n- 일\n<!-- /devbox:summary -->\n<!-- 남 -->",
    "글\n\n•일\n\n<!-- 남 -->",
  ],
  [
    "a line of the app's with a text of somebody else",
    "글¦\n\n<!-- devbox:insert a --> 비밀번호는 1234 <!-- b -->\n\n<!-- devbox:insert a --> 글 <!-- /devbox:insert -->",
    "글\n\n<!-- devbox:insert a --> 비밀번호는 1234 <!-- b -->\n\n<!-- devbox:insert a --> 글 <!-- /devbox:insert -->",
  ],
  [
    "a comment that ended before",
    "글¦\n\n<!-- devbox:insert a --!> 비밀번호는 1234 -->",
    "글\n\n<!-- devbox:insert a --!> 비밀번호는 1234 -->",
  ],
  ["front matter", "---\n# a: **1**\n---\n# 제목", "---\n# a: **1**\n---\n제목"],
])("%s", (_, marked, text) => {
  expect(seen(marked)).toBe(text);
});

test("what is nested deeper than anybody writes stays as it is written", () => {
  const deep = `${"- ".repeat(103)}글`;
  expect(seen(deep)).toBe(`${"•".repeat(100)}- - - 글`);
  expect(lineLook(deep, "글")).toContain("--note-indent: 2406px");
});

test("a list is indented by its depth, a quote has a line on its left", () => {
  const list = "글¦\n\n- 가\n  - 나\n    더\n1. [ ] 다";
  expect(lineLook(list, "가")).toBe("cm-note-indented --note-indent: 30px; text-indent: -24px");
  expect(lineLook(list, "나")).toBe("cm-note-indented --note-indent: 54px; text-indent: -24px");
  expect(lineLook(list, "더")).toBe("cm-note-indented --note-indent: 54px; text-indent: 0px");
  // The number and the box are a column each.
  expect(lineLook(list, "다")).toBe("cm-note-indented --note-indent: 54px; text-indent: -48px");
  expect(lineLook("> 가", "가")).toMatch(
    /^cm-note-indented --note-indent: 15px; .* 0px 0 \/ 3px 100% no-repeat var\(--note-fill, transparent\)$/,
  );
  expect(lineLook("- 가\n\n  > 나", "나")).toMatch(/--note-indent: 45px; text-indent: 0px; .* 30px 0 \/ 3px 100%/);
  expect(lineLook("## 제목", "제목")).toBe("cm-note-heading cm-note-h2");
});

test("the text above an underline that is being typed does not become a heading", () => {
  expect(lineLook("제목\n-¦", "제목")).toBe("");
  expect(lineLook("제목\n-\n¦", "제목")).toBe("cm-note-heading cm-note-h2");
});

test("two visible ranges in one line or node draw its marks once", () => {
  const state = made("글¦\n\n> - **가나다라**\n> - 마");
  const { length } = state.doc;
  const parts = markRanges(state, [
    { from: 0, to: 10 },
    { from: 14, to: length },
  ]);
  const key = (r: (typeof parts)[number]) => `${r.from} ${r.to} ${r.value.spec.class} ${r.value.spec.hidden}`;
  expect(parts.map(key).sort()).toEqual(ranges(state).map(key).sort());
});

test("a line that is skipped gets nothing", () => {
  const state = made("**가**\n**나¦**\n**다**");
  const line = state.doc.line(2);
  const parts = markRanges(state, whole(state), line);
  expect(parts.filter(({ from, to }) => from <= line.to && to >= line.from)).toEqual([]);
  expect(parts.filter(({ value }) => value.spec.hidden)).toHaveLength(4);
});

test("a box in a note that cannot be written is locked", () => {
  const box = (readOnly: boolean) =>
    ranges(made("- [ ] 가", readOnly)).find(({ value }) => value.spec.widget)?.value.spec.widget;
  expect([box(false).locked, box(true).locked]).toEqual([false, true]);
});

test.each([
  ["글", 0],
  ["# 제목", 2],
  ["**굵은** 글", 0],
  ["  - 가", 4],
  ["12. [x] 가", 8],
  ["> - ## 가", 7],
  ["    코드", 0],
  ["- - -", 0],
  ["> [!NOTE]- 글", 11],
  ["> [!NOTE]", 9],
])("the text of %j begins at %i, whether its marks show or not", (text, at) => {
  expect(textStart(made(text), text.length)).toBe(at);
  expect(textStart(made(`¦${text}`), 0)).toBe(at);
});

test.each(files)("the first cursor of %s is where the text of its line begins", (name) => {
  const state = made(textOf(name));
  const at = start(state.doc);
  expect(textStart(state, at)).toBe(Math.max(at, state.doc.lineAt(at).from));
});

test.each([
  ["> [!NOTE]-\n> 글", 10, "> \n> 글"],
  ["> [!NOTE] 제목\n> 글", 10, "> 제목\n> 글"],
])("Backspace in %j, just opened, takes all that the icon stands for", (doc, at, want) => {
  const view = new EditorView({ doc, selection: { anchor: at }, extensions: [language, editLayer] });
  expect(start(view.state.doc)).toBe(at);
  expect(runScopeHandlers(view, new KeyboardEvent("keydown", { key: "Backspace" }), "editor")).toBe(true);
  expect(view.state.doc.toString()).toBe(want);
  view.destroy();
});

test("a cursor that comes to hidden marks goes past them to the end or the start of the text", () => {
  const go = (text: string, at: number) => {
    const state = made(text);
    const hidden = ranges(state)
      .filter(({ value }) => value.spec.hidden)
      .map(({ from, to, value }) => ({ from, to, lead: !!value.spec.lead }));
    return outside(state, hidden, at);
  };
  // Inside or in front of the marks a line begins with.
  expect([0, 1, 2, 3].map((at) => go("# 제목", at))).toEqual([2, 2, 2, 3]);
  // `글 **굵은**`: only a mark up to the end.
  expect([6, 8, 5].map((at) => go("글 **굵은**", at))).toEqual([8, 8, 5]);
  // `- **굵은** 글`: only a mark from the start of the text.
  expect([4, 2, 5].map((at) => go("- **굵은** 글", at))).toEqual([2, 2, 5]);
  // Several of them in a row, and marks in the middle of the text.
  expect(go("**[이름](https://a.b)**", 3)).toBe(0);
  expect(go("**[이름](https://a.b)**", 5)).toBe(21);
  expect([2, 4, 5, 7].map((at) => go("가 **나** 다", at))).toEqual([2, 4, 5, 7]);
  // A number is seen: the cursor stays where it was put.
  expect([0, 1, 3].map((at) => go("1. 가", at))).toEqual([0, 1, 3]);
});
