import { undo } from "@codemirror/commands";
import { markdownLanguage } from "@codemirror/lang-markdown";
import { Compartment, EditorState, Facet, StateEffect, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { useToasts } from "../../ui";
import { findPane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { activeEditors, editorScrolls } from "../documents/editorStates";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { placed, start } from "./editor/touch";
import { linkChange } from "./linkChange";
import { noteKey, noteTarget } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { askSubPage, childFolder, linkLabel, linkPlacement, relativeLink } from "./subPage";
import { showNotes } from "./test-pane";
import { NotesWire } from "./test-wire";

test("link placement belongs to each saved state across later installations and reconfiguration", () => {
  const slot = new Compartment();
  const plain = EditorState.create({ doc: "글", extensions: slot.of([]) });
  expect(linkPlacement.get(plain)).toBeUndefined();
  const first = plain.update({ effects: slot.reconfigure(linkPlacement.install(Facet, linkChange)) }).state;
  const other = () => ({ from: 0, insert: "다른 글" });
  const second = EditorState.create({ extensions: linkPlacement.install(Facet, other) });
  const edited = first.update({ changes: { from: 1, insert: "!" }, effects: slot.reconfigure([]) }).state;
  expect(linkPlacement.get(second)).toBe(other);
  expect(linkPlacement.get(first)).toBe(linkChange);
  expect(linkPlacement.get(edited)).toBeUndefined();
  expect(edited.doc.toString()).toBe("글!");
});

/** `text` with `¦` for the cursor (two for a selection), and what it is after the link went in. */
function put(marked: string): string {
  const [head = "", middle = "", tail] = marked.split("¦");
  const { state } = EditorState.create({ doc: head + middle + (tail ?? ""), extensions: placed }).update({
    selection: { anchor: head.length, head: head.length + (tail === undefined ? 0 : middle.length) },
  });
  return state.update({ changes: linkChange(state, "[새](a/b.md)") }).state.doc.toString();
}
/** The same into a note just opened, in which nobody has put the cursor yet. */
function putFresh(text: string): string {
  const doc = Text.of(text.split("\n"));
  const state = EditorState.create({ doc, selection: { anchor: start(doc) }, extensions: placed });
  return state.update({ changes: linkChange(state, "[새](a/b.md)") }).state.doc.toString();
}

test.each([
  ["at the cursor", "앞¦ 뒤", "앞[새](a/b.md) 뒤"],
  ["after the selected text, which stays", "앞 ¦고른 글¦ 뒤", "앞 고른 글[새](a/b.md) 뒤"],
  ["below a fence", "```\nco¦de\n```\n뒤", "```\ncode\n```\n\n[새](a/b.md)\n\n뒤"],
  [
    "below a fence from before its first character",
    "글\n\n¦```\ncode\n```\n뒤",
    "글\n\n```\ncode\n```\n\n[새](a/b.md)\n\n뒤",
  ],
  ["below a fence from the end of its closing line", "```\ncode\n```¦\n", "```\ncode\n```\n\n[새](a/b.md)\n"],
  ["below a table", "| a |\n| - |\n| ¦1 |\n\n뒤", "| a |\n| - |\n| 1 |\n\n[새](a/b.md)\n\n뒤"],
  ["below front matter", "---\nta¦g: 1\n---\n본문", "---\ntag: 1\n---\n\n[새](a/b.md)\n\n본문"],
  ["below front matter without a last line break", "---\na: 1\n---¦", "---\na: 1\n---\n\n[새](a/b.md)"],
  ["below HTML", "<div>\n¦x\n</div>\n\n뒤", "<div>\nx\n</div>\n\n[새](a/b.md)\n\n뒤"],
  ["below indented code", "글\n\n    co¦de\n", "글\n\n    code\n\n[새](a/b.md)\n"],
  [
    "below the whole list around a fence",
    "- a\n\n  ```\n  ¦x\n  ```\n- b",
    "- a\n\n  ```\n  x\n  ```\n- b\n\n[새](a/b.md)",
  ],
  ["before a fence that is not closed", "글\n```\ncode\n¦more", "글\n\n[새](a/b.md)\n\n```\ncode\nmore"],
  ["before a comment that is not closed", "<!--\n¦x", "[새](a/b.md)\n\n<!--\nx"],
  ["after inline code", "a `co¦de` b", "a `code`[새](a/b.md) b"],
  ["after a link", "a [이¦름](x.md) b", "a [이름](x.md)[새](a/b.md) b"],
  ["after a wiki link", "a [[노¦트]] b", "a [[노트]][새](a/b.md) b"],
  ["apart from a `!` that would make it a picture", "좋아!¦", "좋아! [새](a/b.md)"],
  [
    "at the cursor below indented code that reads as an open comment",
    "글\n\n    <!-- x\n\n뒤 문단\n\n끝¦",
    "글\n\n    <!-- x\n\n뒤 문단\n\n끝[새](a/b.md)",
  ],
  [
    "at the cursor below indented code that reads as a script",
    "    <script src=a>\n\n# 제목\n\n끝¦",
    "    <script src=a>\n\n# 제목\n\n끝[새](a/b.md)",
  ],
  ["to the start of the note when the cursor was put there", "¦글\n\n끝\n", "[새](a/b.md)글\n\n끝\n"],
  ["below a heading at the start from before it", "¦# 제목\n\n끝\n", "# 제목\n\n[새](a/b.md)\n\n끝\n"],
  ["into an empty note", "¦", "[새](a/b.md)"],
  ["below a heading from before it", "글\n\n¦# 제목\n뒤", "글\n\n# 제목\n\n[새](a/b.md)\n\n뒤"],
  ["below a heading from inside its marks", "#¦# 제목", "## 제목\n\n[새](a/b.md)"],
  ["at the cursor at the start of a heading's text", "## ¦제목", "## [새](a/b.md)제목"],
  ["at the cursor in a heading's text", "# 제¦목", "# 제[새](a/b.md)목"],
  ["below an underlined heading from its underline", "제목\n=¦=\n뒤", "제목\n==\n\n[새](a/b.md)\n\n뒤"],
  ["below the list from before a mark", "- a\n¦- b\n- c", "- a\n- b\n- c\n\n[새](a/b.md)"],
  ["below the list from right after a dash", "-¦ a", "- a\n\n[새](a/b.md)"],
  ["below the list from before a task box", "- ¦[ ] 일", "- [ ] 일\n\n[새](a/b.md)"],
  ["below the list from inside a number", "1¦. a", "1. a\n\n[새](a/b.md)"],
  ["at the cursor in a list item's text", "- ¦a", "- [새](a/b.md)a"],
  ["below the quote from inside its marks", "> a\n¦> b\n\n뒤", "> a\n> b\n\n[새](a/b.md)\n\n뒤"],
  ["below the quote from before its first mark", "글\n\n¦> a", "글\n\n> a\n\n[새](a/b.md)"],
])("the link goes %s", (_, before, after) => {
  expect(put(before)).toBe(after);
});

test.each([
  ["to the end", "# 제목\n\n끝\n", "# 제목\n\n끝\n\n[새](a/b.md)\n"],
  ["to the end of plain text", "글\n\n끝", "글\n\n끝\n\n[새](a/b.md)"],
  ["into an empty note", "", "[새](a/b.md)"],
  ["below front matter that is all there is", "---\na: 1\n---", "---\na: 1\n---\n\n[새](a/b.md)"],
  ["into a blank body after properties", "---\na: 1\n---\n \n", "---\na: 1\n---\n[새](a/b.md) \n"],
  ["before a fence left open at the end", "글\n\n```\ncode", "글\n\n[새](a/b.md)\n\n```\ncode"],
])("with no cursor placed the link goes %s", (_, before, after) => {
  expect(putFresh(before)).toBe(after);
});

test("a label is one line, cut at 200 characters before it is escaped", () => {
  expect(linkLabel(" a\n\tb  [c] `d` \\ <e> ")).toBe("a b \\[c\\] \\`d\\` \\\\ \\<e>");
  expect(linkLabel(`${"가".repeat(199)}[]`)).toBe(`${"가".repeat(199)}\\[`);
  expect(linkLabel("<!-- devbox:x")).toBe("&lt;!-- devbox:x");
});

/** `markdown_note_target` and `join_relative` of the daemon's `links.rs`. */
function resolve(from: string, dest: string): string | undefined {
  if (/^[^/]+:/.test(dest) || /^[/#]/.test(dest) || dest.includes("\\")) return undefined;
  const path = decodeURIComponent(dest.split("#")[0]!);
  if (!/\.md$/i.test(path)) return undefined;
  const parts = from.split("/").slice(0, -1);
  for (const part of path.split("/")) {
    if (part === "..") parts.pop();
    else if (part && part !== ".") parts.push(part);
  }
  return parts.join("/");
}

test.each([
  ["운영/장애.md", "운영/장애/C# (초안).md"],
  ["장애.md", "장애/성능 30% 개선.md"],
  ["a/b/c.md", "a/d/e?.md"],
  ["a:b.md", "a:b/새 점검.md"],
])("a link from %s to %s is read back as that note", (from, to) => {
  const dest = relativeLink(from, to);
  const source = `[x](${dest})`;
  // The whole of it is one destination for Markdown.
  const url = markdownLanguage.parser.parse(source).topNode.firstChild?.firstChild?.getChild("URL");
  expect(url && source.slice(url.from, url.to)).toBe(dest);
  expect(resolve(from, dest)).toBe(to);
});

test("the folder of a sub-page is the parent's name", () => {
  expect(childFolder("운영/장애.md")).toBe("운영/장애");
  expect(relativeLink("운영/장애.md", "운영/장애/새 점검.md")).toBe("장애/새%20점검.md");
});

const parent = "장애.md";
const child = "장애/새 점검 2.md";
const link = "[새 점검](장애/새%20점검%202.md)";
// No cursor was placed: the link goes to the end.
const linked = `부모 글\n\n${link}`;
let wire: NotesWire;
let answer: () => void;

beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(260);
  resetWorkbench();
  localStorage.clear();
  useToasts.setState({ items: [] });
  useNoteViews.setState({ modes: {}, last: "edit" });
  wire = new NotesWire();
  wire.docs.write(noteKey(parent), "부모 글");
  wire.tree = [{ path: parent, dir: false, title: "장애" }];
  wire.handlers["notes.create"] = () =>
    new Promise((done) => {
      answer = () => {
        wire.docs.write(noteKey(child), "# 새 점검\n");
        done({ path: child, rev: null });
      };
    });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const parentDoc = () =>
  Object.values(useDocuments.getState().docs).find((d) => keyId(d.key) === keyId(noteKey(parent)));
const note = () => within(screen.getByRole("article", { name: "노트 장애" }));
const view = () => {
  // The dialog hides the note from the roles while it is open.
  const article = screen.getByRole("article", { name: "노트 장애", hidden: true });
  return EditorView.findFromDOM(within(article).getByRole("textbox", { name: "노트 편집기", hidden: true }))!;
};
const childTab = () => findPane(useWorkbench.getState().layout, targetKey(noteTarget(child)))?.tab;
const answered = () => act(async () => answer());
/** Something typed right before the link goes in: one undo must not take it along. */
const typeBeforeCursor = () =>
  act(() => view().dispatch({ changes: { from: 0, insert: "앞" }, selection: { anchor: 1 }, userEvent: "input.type" }));
const typed = `앞${link}부모 글`;

async function ask(beforeDialog?: () => void) {
  showNotes(wire);
  await userEvent.click(await screen.findByRole("button", { name: "장애" }, { timeout: 15_000 }));
  // The header can be ready while the body is still loading.
  const editor = await screen.findByRole("textbox", { name: "노트 편집기" }, { timeout: 10_000 });
  await waitFor(() => expect(editor).toHaveAttribute("aria-readonly", "false"));
  const add = await screen.findByRole("button", { name: "하위 페이지 추가" });
  await waitFor(() => expect(add).toBeEnabled());
  beforeDialog?.();
  await userEvent.click(add);
  const dialog = within(screen.getByRole("dialog", { name: "하위 페이지 추가" }));
  await userEvent.type(dialog.getByRole("textbox", { name: "제목" }), "새 점검{Enter}");
  await waitFor(() => expect(wire.requests("notes.create")).toHaveLength(1));
  return dialog;
}

test("the link names the note the daemon made, which opens as a normal tab; one undo removes the link", async () => {
  await ask();
  typeBeforeCursor();
  await answered();
  await waitFor(() => expect(childTab()).toBeDefined());
  expect(childTab()?.preview).toBeFalsy();
  expect(wire.requests("notes.create")).toEqual([{ folder: "장애", title: "새 점검", template: null }]);
  await waitFor(() => expect(parentDoc()?.text).toBe(typed));
  act(() => void openTarget(noteTarget(parent)));
  await waitFor(() => expect(view().state.doc.toString()).toBe(typed));
  act(() => void undo(view()));
  expect(view().state.doc.toString()).toBe("앞부모 글");
});

test("a sub-page opens to be written also when the last note was read", async () => {
  useNoteViews.setState({ modes: { [parent]: "edit" }, last: "read" });
  await ask();
  await answered();
  await waitFor(() => expect(childTab()).toBeDefined());
  expect(useNoteViews.getState().modes[child]).toBe("edit");
});

test("a filtered sub-page insertion leaves a retry for the same child", async () => {
  await ask();
  const guard = new Compartment();
  const lock = guard.of(EditorState.changeFilter.of(() => false));
  act(() => view().dispatch({ effects: StateEffect.appendConfig.of(lock) }));
  await answered();
  expect(parentDoc()?.text).toBe("부모 글");
  expect(childTab()).toBeUndefined();
  const retry = await screen.findByRole("button", { name: "링크 다시 넣기" });
  act(() => view().dispatch({ effects: guard.reconfigure([]) }));
  await userEvent.click(retry);
  expect(parentDoc()?.text).toBe(linked);
  expect(wire.requests("notes.create")).toHaveLength(1);
});

test("a parent another window took keeps its text; [링크 다시 넣기] puts the link in once", async () => {
  await ask();
  await takeAway();
  await answered();
  expect(await screen.findByText("‘장애/새 점검 2’ 노트를 만들었지만 링크를 넣지 못했습니다.")).toBeVisible();
  expect(parentDoc()?.text).toBe("부모 글");
  expect(childTab()).toBeUndefined();
  const again = note().getByRole("button", { name: "링크 다시 넣기" });
  expect(again).toBeDisabled();
  const reason = "다른 창에서 편집 중입니다. [여기로 가져오기]를 먼저 누르세요.";
  expect(again).toHaveAttribute("title", reason);
  expect(note().getByRole("button", { name: "하위 페이지 추가" })).toHaveAttribute("title", reason);

  await userEvent.click(note().getByRole("button", { name: "여기로 가져오기" }));
  await waitFor(() => expect(again).toBeEnabled());
  await userEvent.click(again);
  await waitFor(() => expect(parentDoc()?.text).toBe(linked));
  expect(screen.queryByRole("button", { name: "링크 다시 넣기" })).toBeNull();
});

test("[링크 다시 넣기] pressed twice during a composition puts one link in, and the line is back when none went in", async () => {
  await ask();
  await takeAway();
  await answered();
  const compose = (type: "compositionstart" | "compositionend") =>
    act(() => void view().contentDOM.dispatchEvent(new CompositionEvent(type, { bubbles: true })));
  const pressTwice = async () => {
    const again = await screen.findByRole("button", { name: "링크 다시 넣기" });
    await userEvent.click(note().getByRole("button", { name: "여기로 가져오기" }));
    await waitFor(() => expect(again).toBeEnabled());
    compose("compositionstart");
    await userEvent.dblClick(again);
    expect(screen.queryByRole("button", { name: "링크 다시 넣기" })).toBeNull();
    expect(parentDoc()?.text).toBe("부모 글");
  };

  await pressTwice();
  await takeAway();
  expect(await screen.findAllByRole("button", { name: "링크 다시 넣기" })).toHaveLength(1);
  expect(parentDoc()?.text).toBe("부모 글");

  await pressTwice();
  compose("compositionend");
  await waitFor(() => expect(parentDoc()?.text).toBe(linked));
  expect(screen.queryByRole("button", { name: "링크 다시 넣기" })).toBeNull();
});

test("the reading position below a hidden parent's cursor follows the new link", async () => {
  const text = "부모 글\n" + "다음 줄\n".repeat(150);
  wire.docs.write(noteKey(parent), text);
  wire.docs.write(noteKey("다른.md"), "다른 글");
  await ask(() => {
    typeBeforeCursor();
    const editor = view();
    editor.scrollDOM.scrollTop = editor.lineBlockAt(editor.state.doc.line(80).from).top;
  });
  const { id } = parentDoc()!;
  const changes = view().state.changes({ from: 1, insert: link });
  act(() => void openTarget(noteTarget("다른.md")));
  await waitFor(() => expect(activeEditors.has(id)).toBe(false));
  await waitFor(() => expect(useDocuments.getState().find(noteKey("다른.md"))?.text).toBe("다른 글"));
  const saved = editorScrolls.get(id)!;
  const mapped = saved.map(changes);
  expect(mapped).not.toEqual(saved);
  await answered();
  expect(parentDoc()?.text).toBe("앞" + link + text);
  expect(editorScrolls.get(id)).toEqual(mapped);
  expect(useDocuments.getState().find(noteKey("다른.md"))?.text).toBe("다른 글");
  act(() => void openTarget(noteTarget(parent)));
  await waitFor(() => expect(view().state.doc.toString()).toBe("앞" + link + text));
  act(() => void undo(view()));
  expect(view().state.doc.toString()).toBe("앞" + text);
});

test.each(["edit", "source"] as const)("a parent in %s behind another tab still gets the link, once", async (mode) => {
  useNoteViews.setState({ last: mode });
  wire.docs.write(noteKey("다른.md"), "다른 글");
  await ask();
  typeBeforeCursor();
  const { id } = parentDoc()!;
  act(() => void openTarget(noteTarget("다른.md")));
  // No view of the parent is left: the link goes into its stored state.
  await waitFor(() => expect(activeEditors.get(id)).toBeUndefined());
  await answered();
  await waitFor(() => expect(parentDoc()?.text).toBe(typed));
  act(() => void openTarget(noteTarget(parent)));
  await waitFor(() => expect(view().state.doc.toString()).toBe(typed));
  act(() => void undo(view()));
  expect(view().state.doc.toString()).toBe("앞부모 글");
});

test.each([
  ["stays on screen", false],
  ["leaves the screen", true],
])("a link waits for a composition in a parent that %s, and goes in once", async (_, leaves) => {
  wire.docs.write(noteKey("다른.md"), "다른 글");
  await ask();
  typeBeforeCursor();
  const { contentDOM } = view();
  contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
  await answered();
  expect(parentDoc()?.text).toBe("앞부모 글");
  expect(childTab()).toBeUndefined();
  expect(screen.queryByRole("button", { name: "링크 다시 넣기" })).toBeNull();
  if (leaves) act(() => void openTarget(noteTarget("다른.md")));
  else act(() => void contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })));
  await waitFor(() => expect(childTab()).toBeDefined());
  expect(parentDoc()?.text).toBe(typed);
  expect(screen.queryByRole("button", { name: "링크 다시 넣기" })).toBeNull();
});

test("a parent renamed while the note is made gets the link from its new place", async () => {
  await ask();
  const from = noteKey(parent);
  const to = noteKey("운영/장애.md");
  wire.docs.move(from, to);
  act(() => wire.emit("documents.moved", { from, to }));
  const moved = () => Object.values(useDocuments.getState().docs).find((d) => keyId(d.key) === keyId(to));
  await waitFor(() => expect(moved()).toBeDefined());
  await answered();
  await waitFor(() => expect(moved()?.text).toBe("부모 글\n\n[새 점검](../장애/새%20점검%202.md)"));
});

test("a parent closed and opened again as another document is left alone until asked", async () => {
  await ask();
  const first = parentDoc()!;
  act(() => {
    useDocuments.getState().close(first.key);
    useDocuments.getState().open(first.key, first.policy);
  });
  await waitFor(() => expect(parentDoc()?.state).toBe("Clean"));
  expect(parentDoc()?.id).not.toBe(first.id);
  await answered();
  const again = await screen.findByRole("button", { name: "링크 다시 넣기" });
  expect(parentDoc()?.text).toBe("부모 글");
  await waitFor(() => expect(again).toBeEnabled());
  await userEvent.click(again);
  await waitFor(() => expect(parentDoc()?.text).toBe(linked));
});

/** Another window takes the parent over. */
async function takeAway() {
  const key = noteKey(parent);
  const leaseId = parentDoc()!.leaseId!;
  await wire.docs.call("documents.take", { key, policy: { kind: "note" }, windowId: "popout-note-1" });
  act(() => wire.emit("documents.lease_lost", { key, leaseId }));
  await waitFor(() => expect(parentDoc()?.state).toBe("ReadOnly"));
}

test("a hidden parent another window took keeps its text", async () => {
  wire.docs.write(noteKey("다른.md"), "다른 글");
  await ask();
  const { id } = parentDoc()!;
  act(() => void openTarget(noteTarget("다른.md")));
  await waitFor(() => expect(activeEditors.get(id)).toBeUndefined());
  await takeAway();
  await answered();
  act(() => void openTarget(noteTarget(parent)));
  expect(await screen.findByRole("button", { name: "링크 다시 넣기" })).toBeDisabled();
  expect(parentDoc()?.text).toBe("부모 글");
});

test("a parent locked while the dialog is open sends nothing and says why", async () => {
  showNotes(wire);
  await userEvent.click(await screen.findByRole("button", { name: "장애" }, { timeout: 15_000 }));
  const add = await screen.findByRole("button", { name: "하위 페이지 추가" });
  await waitFor(() => expect(add).toBeEnabled());
  await userEvent.click(add);
  const dialog = within(screen.getByRole("dialog", { name: "하위 페이지 추가" }));
  await takeAway();
  await userEvent.type(dialog.getByRole("textbox", { name: "제목" }), "새 점검{Enter}");
  expect(await dialog.findByRole("alert")).toHaveTextContent("다른 창에서 편집 중입니다.");
  expect(wire.requests("notes.create")).toEqual([]);
});

test("a refused creation keeps the dialog and the title", async () => {
  wire.handlers["notes.create"] = () => {
    throw new RpcError("notes.invalid_name");
  };
  const dialog = await ask();
  expect(await dialog.findByRole("alert")).toBeVisible();
  expect(dialog.getByRole("textbox", { name: "제목" })).toHaveValue("새 점검");
  expect(parentDoc()?.text).toBe("부모 글");
});

test("what the palette asks for opens the dialog of that note", async () => {
  showNotes(wire);
  await userEvent.click(await screen.findByRole("button", { name: "장애" }, { timeout: 15_000 }));
  await screen.findByRole("article", { name: "노트 장애" });
  await waitFor(() => expect(note().getByRole("button", { name: "하위 페이지 추가" })).toBeEnabled());
  act(() => askSubPage(parent));
  expect(await screen.findByRole("dialog", { name: "하위 페이지 추가" })).toBeVisible();
});
