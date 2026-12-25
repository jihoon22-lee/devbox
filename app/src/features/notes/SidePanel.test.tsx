import { markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { activeEditors } from "../documents/editorStates";
import * as outlineOf from "./outline";
import { headings } from "./outline";
import { SidePanel } from "./SidePanel";
import { holdNote, NotesWire } from "./test-wire";
import { headingNow } from "./useOutline";

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const TEXT = "# 첫째\n\n## 준비\n\n가\n\n## 준비\n\n나\n";
let wire: NotesWire;
let editor: EditorView;

beforeEach(() => {
  // jsdom has no layout: give the virtual list a viewport.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(220);
  wire = new NotesWire();
  wire.handlers["notes.backlinks"] = () => ({
    rev: "1",
    items: [{ src: "b.md", title: "B", line: 1, fromUtf16: 0 }],
    truncated: false,
  });
  holdNote("a.md", TEXT);
  editor = new EditorView({
    parent: document.body,
    state: EditorState.create({ doc: TEXT, extensions: markdown({ base: markdownLanguage }) }),
  });
  activeEditors.set("a.md", editor);
});
afterEach(() => {
  cleanup();
  editor.destroy();
  activeEditors.clear();
  vi.restoreAllMocks();
});

const panel = (narrow: boolean, on = { outline: true, backlinks: true }) => (
  <RpcProvider client={wire.client}>
    <SidePanel path="a.md" {...on} narrow={narrow} onOpen={() => {}} />
  </RpcProvider>
);
const outline = () => within(screen.getByRole("navigation", { name: "목차" }));
const backlinks = () => within(screen.getByRole("complementary", { name: "백링크" }));

test("a narrow pane shows two head lines and opens one at a time; a wide one shows both again", async () => {
  const view = render(panel(false));
  await backlinks().findByRole("button", { name: /B/ });
  expect(outline().getAllByRole("button", { name: "준비" })).toHaveLength(2);

  view.rerender(panel(true));
  expect(screen.getAllByRole("button").map((b) => b.textContent)).toEqual(["목차 3", "백링크 1"]);
  await userEvent.click(screen.getByRole("button", { name: "목차 3" }));
  expect(outline().getByRole("button", { name: "첫째" })).toBeVisible();
  expect(backlinks().queryByRole("button", { name: /B/ })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "백링크 1" }));
  expect(backlinks().getByRole("button", { name: /B/ })).toBeVisible();
  expect(outline().queryByRole("button", { name: "첫째" })).toBeNull();
  expect(screen.getByRole("button", { name: "목차 3" })).toHaveAttribute("aria-expanded", "false");

  view.rerender(panel(false));
  expect(outline().getByRole("button", { name: "첫째" })).toBeVisible();
  expect(backlinks().getByRole("button", { name: /B/ })).toBeVisible();
  expect(screen.queryByRole("button", { name: "백링크 1" })).toBeNull();
});

test("a section that is off is not there, narrow or wide", () => {
  render(panel(true, { outline: false, backlinks: true }));
  expect(screen.queryByRole("navigation", { name: "목차" })).toBeNull();
});

test("the second of two headings of one text puts the cursor at its own first letter", async () => {
  const scrolled = vi.spyOn(EditorView, "scrollIntoView");
  render(panel(false));
  await userEvent.click(outline().getAllByRole("button", { name: "준비" })[1]!);
  const at = TEXT.lastIndexOf("## 준비");
  expect(editor.state.selection.main.head).toBe(at + 3);
  expect(scrolled).toHaveBeenCalledWith(at, { y: "start", yMargin: 8 });
  expect(editor.hasFocus).toBe(true);
  expect(editor.state.doc.toString()).toBe(TEXT);
});

test("a note without a heading says so", async () => {
  holdNote("a.md", "글\n");
  render(panel(false));
  expect(outline().getByText("제목이 없습니다.")).toBeVisible();
});

test("a heading that moved since the list was made is read again, by its order", () => {
  const state = (doc: string) => EditorState.create({ doc, extensions: markdown({ base: markdownLanguage }) });
  const old = state(TEXT);
  const list = headings(old, markdownLanguage.parser.parse(TEXT));
  const now = state(`새 문단\n\n${TEXT}`);
  expect(headingNow(now, list, 2)?.at).toBe(now.doc.toString().lastIndexOf("## 준비"));
  expect(headingNow(now, list, 1)?.at).toBe(now.doc.toString().indexOf("## 준비"));
  expect(headingNow(state("글"), list, 1)).toBeUndefined();
});

test("the kept place of a heading is looked at first, and only a lost one is read again", () => {
  const state = (doc: string) => EditorState.create({ doc, extensions: markdown({ base: markdownLanguage }) });
  const list = headings(state(TEXT), markdownLanguage.parser.parse(TEXT));
  const read = vi.spyOn(outlineOf, "headingsWithin");
  expect(headingNow(state(TEXT), list, 2)?.at).toBe(TEXT.lastIndexOf("## 준비"));
  expect(read).not.toHaveBeenCalled();
  headingNow(state(`새 문단\n\n${TEXT}`), list, 2);
  expect(read).toHaveBeenCalledTimes(1);
});

test("a reading that does not finish in time still goes to the best known place", () => {
  const list = headings(EditorState.create({ doc: TEXT }), markdownLanguage.parser.parse(TEXT));
  vi.spyOn(outlineOf, "headingsWithin").mockReturnValue(undefined);
  const moved = EditorState.create({ doc: `새 문단\n\n${TEXT}` });
  expect(headingNow(moved, list, 2)).toEqual(list[2]);
  expect(headingNow(EditorState.create({ doc: "글" }), list, 2)?.at).toBe(1);
});
