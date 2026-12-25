import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { closeCompletion } from "@codemirror/autocomplete";
import { ensureSyntaxTree } from "@codemirror/language";
import { EditorState, type Extension, Text, type TransactionSpec } from "@codemirror/state";
import { Decoration, EditorView, showTooltip } from "@codemirror/view";
import { afterEach, describe, expect, test, vi } from "vitest";
import { noteLanguage } from "../markdown/language";
import { wikiCompletion } from "../wikiComplete";
import { noteHost } from "./guard";
import { linkAt, links } from "./links";
import { refresh } from "./marks";
import { placed, start } from "./touch";

const language = await noteLanguage();
/** `¦` is the cursor; without one the note was just opened. */
function made(marked: string) {
  const at = marked.indexOf("¦");
  const text = marked.replace("¦", "");
  const state = EditorState.create({
    doc: text,
    selection: { anchor: start(EditorState.create({ doc: text }).doc) },
    extensions: [language, placed, links],
  });
  ensureSyntaxTree(state, text.length, 5000);
  // The tree goes into the next state only: this one has what was read in its first 20 ms.
  return state.update(at < 0 ? {} : { selection: { anchor: at } }).state;
}
/** The text of the link the cursor is in, and where it leads. */
function led(marked: string) {
  const state = made(marked);
  const found = linkAt(state, state.selection.main.head);
  return found && [state.sliceDoc(found.from, found.to), found.link];
}

const LINKS = readFileSync(resolve(__dirname, "../../../../../crates/notes/tests/fixtures/awkward/links.md"), "utf8");
test("the links of links.md lead where the reading view goes", () => {
  const state = made(LINKS);
  const found: unknown[] = [];
  for (let at = 0; at < LINKS.length; at++) {
    const link = linkAt(state, at, 1);
    if (link?.from === at) found.push([LINKS.slice(link.from, link.to), link.link]);
  }
  const wiki = (target: string) => ({ kind: "wiki", target });
  const web = (href: string) => ({ kind: "web", href });
  const devbox = (kind: string, id: string) => ({ kind: "devbox", link: { kind, id } });
  expect(found).toEqual([
    ["[[노트]]", wiki("노트")],
    ["[[노트|이름]]", wiki("노트")],
    ["[[노트#제목]]", wiki("노트#제목")],
    ["[[#같은 노트]]", wiki("#같은 노트")],
    ["[[노트|**굵은** 이름]]", wiki("노트")],
    ["[[빈 이름|]]", wiki("빈 이름")],
    ["[[1]](https://example.com/one)", web("https://example.com/one")],
    ["[[2]]", web("https://example.com/two")],
    ["[[표]]", wiki("표")],
    ["[보통 [[안쪽]] 링크](x.md)", { kind: "md", href: "x.md" }],
    ['[상대 링크](other.md "제목")', { kind: "md", href: "other.md" }],
    ["[일](devbox:task/abc123)", devbox("task", "abc123")],
    ["[실행](devbox:run/0a)", devbox("run", "0a")],
    ["[프로젝트](devbox:project/p9)", devbox("project", "p9")],
    ["https://example.com/two", web("https://example.com/two")],
  ]);
});

test.each<[string, string, unknown]>([
  ["the start of a link", "앞 ¦[글](a.md) 뒤", ["[글](a.md)", { kind: "md", href: "a.md" }]],
  ["the end of a link", "앞 [글](a.md)¦ 뒤", ["[글](a.md)", { kind: "md", href: "a.md" }]],
  ["beside a link", "앞¦ [글](a.md) 뒤", null],
  ["two that meet, at the end of one", "[글](a.md)¦[[나]]", ["[글](a.md)", { kind: "md", href: "a.md" }]],
  [
    "a wiki link in the text of a link",
    "[보통 [[안¦쪽]]](x.md)",
    ["[보통 [[안쪽]]](x.md)", { kind: "md", href: "x.md" }],
  ],
  ["a picture in a link", "[![그¦림](a.png)](x.md)", ["[![그림](a.png)](x.md)", { kind: "md", href: "x.md" }]],
  ["a picture", "![그¦림](https://e.com/a.png)", null],
  ["an address in angle brackets", "[글¦](<b c.md>)", ["[글](<b c.md>)", { kind: "md", href: "b c.md" }]],
  ["an escaped address", "[글¦](a\\_b.md)", ["[글](a\\_b.md)", { kind: "md", href: "a_b.md" }]],
  [
    "a link with an address as its text",
    "[https://e.c¦om](https://e.org)",
    ["[https://e.com](https://e.org)", { kind: "web", href: "https://e.org" }],
  ],
  ["a reference with one", "[https://e.c¦om][a]\n\n[a]: b.md", ["[https://e.com][a]", { kind: "md", href: "b.md" }]],
  ["an address in brackets", "[앞 https://e.c¦om]", ["https://e.com", { kind: "web", href: "https://e.com" }]],
  ["an address in the text", "앞 https://e.com¦/a 뒤", ["https://e.com/a", { kind: "web", href: "https://e.com/a" }]],
  ["one in angle brackets", "앞 <https://e.c¦om/a>", ["https://e.com/a", { kind: "web", href: "https://e.com/a" }]],
  ["a mail address", "앞 a@e.m¦d 뒤", null],
  ["a reference", "[글¦][이름]\n\n[이름]: <b.md>", ["[글][이름]", { kind: "md", href: "b.md" }]],
  ["a reference by its text", "[이 름¦][]\n\n[이  름]: b.md", ["[이 름][]", { kind: "md", href: "b.md" }]],
  ["the first of two definitions", "[글¦][A]\n\n[a]: b.md\n[A]: c.md", ["[글][A]", { kind: "md", href: "b.md" }]],
  ["a definition in a quote", "[글¦][a]\n\n> [a]: b.md", ["[글][a]", { kind: "md", href: "b.md" }]],
  ["a definition in code is none", "[글¦][a]\n\n```\n[a]: b.md\n```", null],
  ["a reference by its name alone", "[이¦름] 뒤\n\n[이름]: b.md", ["[이름]", { kind: "md", href: "b.md" }]],
  ["a wiki link in brackets", "[참고: [[노¦트]]]", ["[[노트]]", { kind: "wiki", target: "노트" }]],
  ["a footnote", "[중요¦][^1] 글\n\n[^1]: https://e.com", null],
  ["the mark of a footnote", "글[^1¦]\n\n[^1]: https://e.com", null],
  ["a reference without a definition", "배열[0¦][1]", null],
  ["words in brackets", "[중¦요] 공지", null],
  ["another file", "[글¦](a.pdf)", null],
  ["another scheme", "[글¦](mailto:a@e.md)", null],
  ["a wiki link of code", "`[[노¦트]]`", null],
  ["a link in a fence", "```md\n[글¦](a.md)\n```", null],
  ["a link in front matter", "---\na: '[[노¦트]]'\n---\n글", null],
])("%s", (_, marked, wanted) => {
  expect(led(marked)).toEqual(wanted);
});

describe("the bubble", () => {
  const tip = (state: EditorState) => state.facet(showTooltip).find((shown) => shown) ?? null;
  const after = (state: EditorState, ...specs: TransactionSpec[]) =>
    specs.reduce((now, spec) => now.update(spec).state, state);

  test("stands at the end of the link the cursor is in", () => {
    expect(tip(made("앞 [글¦](a.md) 뒤"))).toMatchObject({ pos: 11, above: false });
    expect(tip(made("앞¦ [글](a.md) 뒤"))).toBeNull();
    expect(tip(made("배열[0¦][1]"))).toBeNull();
  });

  test("is not there for a selection, two cursors or a note just opened", () => {
    const state = made("앞 [글¦](a.md) 뒤");
    expect(tip(after(state, { selection: { anchor: 3, head: 4 } }))).toBeNull();
    expect(tip(made("[글](a.md) 뒤"))).toBeNull();
  });

  test("is one object while its target is the same, and keeps its element when the link moves", () => {
    const state = made("앞 [글¦](a.md) 뒤");
    const first = tip(state);
    expect(tip(after(state, { selection: { anchor: 5 } }))).toBe(first);
    expect(tip(after(state, { changes: { from: 13, insert: "." } }))).toBe(first);
    const moved = tip(after(state, { changes: { from: 0, insert: "더 " } }));
    expect(moved).toMatchObject({ pos: 13 });
    expect(moved?.create).toBe(first?.create);
    const written = tip(after(state, { changes: { from: 4, insert: "씨" }, selection: { anchor: 5 } }));
    expect(written?.create).toBe(first?.create);
    const other = tip(after(state, { changes: { from: 6, insert: "b" } }));
    expect(other?.create).not.toBe(first?.create);
  });

  test("no key goes through the whole note; the next move of the cursor finds what a reference names", () => {
    const wiki = made("[[노¦트]]\n\n[a]: b.md");
    const reference = made("[글][¦]\n\n[a]: b.md");
    const lines = vi.spyOn(Text.prototype, "iterLines");
    expect(tip(after(wiki, { changes: { from: 3, insert: "a" }, selection: { anchor: 4 } }))).not.toBeNull();
    const typed = after(reference, { changes: { from: 4, insert: "a" }, selection: { anchor: 5 } });
    expect(tip(typed)).toBeNull();
    expect(lines).not.toHaveBeenCalled();
    const moved = after(typed, { selection: { anchor: 4 } });
    expect(tip(moved)).not.toBeNull();
    lines.mockClear();
    expect(tip(after(moved, { changes: { from: 2, insert: "씨" } }))?.create).toBe(tip(moved)?.create);
    expect(lines).not.toHaveBeenCalled();
    lines.mockRestore();
  });

  test("goes while a word is composed and comes back when that is over", () => {
    const state = made("앞 [글¦](a.md) 뒤");
    const composed = after(state, { changes: { from: 4, insert: "가" }, userEvent: "input.type.compose" });
    expect(tip(composed)).toBeNull();
    expect(tip(after(composed, {}))).toBeNull();
    expect(tip(after(composed, { effects: refresh.of(null) }))).toMatchObject({ pos: 12 });
  });
});

describe("on the screen", () => {
  const views: EditorView[] = [];
  afterEach(() => {
    for (const view of views.splice(0)) view.destroy();
  });
  const open = (marked: string, more: Extension = []) => {
    const follow = vi.fn();
    const state = made(marked);
    const view = new EditorView({
      parent: document.body,
      state: EditorState.create({
        doc: state.doc,
        extensions: [language, placed, links, more, noteHost.of({ docId: () => "note", leave() {}, follow, say() {} })],
      }),
    });
    views.push(view);
    ensureSyntaxTree(view.state, view.state.doc.length, 5000);
    view.dispatch({ selection: state.selection });
    const bubble = view.dom.querySelector(".cm-note-bubble");
    return { view, follow, text: bubble?.querySelector("span")?.textContent, button: bubble?.querySelector("button") };
  };

  test("the button opens what the bubble names, once", () => {
    const { follow, text, button } = open("[글¦](devbox:run/0a)");
    expect([text, button?.textContent]).toEqual(["devbox:run/0a", "열기"]);
    button?.click();
    expect(follow.mock.calls).toEqual([[{ kind: "devbox", link: { kind: "run", id: "0a" } }]]);
  });

  test("a wiki link with the name of a definition opens what that gives", () => {
    const { follow, text, button } = open("[[1¦]] 뒤\n\n[1]: https://e.com/one");
    expect(text).toBe("1");
    button?.click();
    expect(follow.mock.calls).toEqual([[{ kind: "web", href: "https://e.com/one" }]]);
  });

  test("the bubble leaves its place to the list of completions", async () => {
    const notes = wikiCompletion(
      () => [{ path: "노트.md", title: "" }],
      () => null,
    );
    const { view } = open("[[¦]] [글](a.md)", notes);
    const bubble = () => view.dom.querySelector(".cm-note-bubble");
    const list = () => view.dom.querySelector(".cm-tooltip-autocomplete");
    const type = (text: string) => view.dispatch(view.state.replaceSelection(text), { userEvent: "input.type" });
    for (const letter of "노트") {
      type(letter);
      // Not for the moment either until the list comes.
      expect(bubble()).toBeNull();
      await vi.waitFor(() => expect(list()).not.toBeNull(), { timeout: 10_000 });
      expect(bubble()).toBeNull();
    }
    closeCompletion(view);
    expect(bubble()?.textContent).toBe("노트열기");

    // Elsewhere each key asks for a list too, and none comes: the bubble that is there stays.
    view.dispatch({ selection: { anchor: 9 } });
    const shown = bubble();
    expect(shown?.textContent).toBe("a.md열기");
    type("씨");
    expect(bubble()).toBe(shown);
    await new Promise((done) => setTimeout(done, 300));
    expect(bubble()).toBe(shown);
  });

  test("a press that turned into a drag does not open the link at the next one", () => {
    const drawn = Decoration.set(Decoration.mark({ class: "cm-note-link" }).range(0, 9));
    const { view, follow } = open("[글](a.md) 뒤¦", EditorView.decorations.of(drawn));
    vi.spyOn(view, "posAndSideAtCoords").mockReturnValue({ pos: 1, assoc: 1 });
    const link = view.dom.querySelector(".cm-note-link");
    const send = (type: string) =>
      link?.dispatchEvent(new MouseEvent(type, { bubbles: true, cancelable: true, ctrlKey: true, buttons: 1 }));
    send("mousedown");
    send("dragend");
    send("mousedown");
    expect(follow).not.toHaveBeenCalled();
    send("mouseup");
    expect(follow).toHaveBeenCalledTimes(1);
  });

  test("a long target is cut, and what opens is whole", () => {
    const href = `https://e.com/${"a".repeat(200)}`;
    const { follow, text, button } = open(`[글¦](${href})`);
    expect(text).toHaveLength(120);
    expect(text?.endsWith("…")).toBe(true);
    button?.click();
    expect(follow).toHaveBeenCalledWith({ kind: "web", href });
  });

  test("the target is text, never markup", () => {
    const { view, text } = open("[글¦](https://e.com/<img src=x>)".replace("<img src=x>", "<img/src=x>"));
    expect(text).toBe("https://e.com/<img/src=x>");
    expect(view.dom.querySelector("img")).toBeNull();
  });
});
