import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { forceParsing } from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterAll, afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider } from "../../ui";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { drawnAt, hiddenFolds } from "./editor/blocks";
import { linkAt } from "./editor/links";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import { NotesSession } from "./session";
import { NotesWire } from "./test-wire";

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const AWKWARD = resolve(__dirname, "../../../../crates/notes/tests/fixtures/awkward");
const NOTES = readdirSync(AWKWARD).filter((name) => name.endsWith(".md"));
/** The text of the file as the editor has it: no byte order mark, one kind of line end. */
const textOf = (name: string) =>
  readFileSync(resolve(AWKWARD, name), "utf8")
    .replace(/^\uFEFF/, "")
    .replace(/\r\n?/g, "\n");

beforeEach(() => {
  localStorage.clear();
  // Else CodeMirror finds every line flat, and the pointer is always over the same one.
  const { getBoundingClientRect } = Element.prototype;
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return this.classList.contains("cm-line") ? new DOMRect(0, 0, 600, 14) : getBoundingClientRect.call(this);
  });
});
afterEach(cleanup);
const linked = new Set<string>();
const menus = new Set<string>();
const lists = new Set<string>();
const folded = new Set<string>();
const opened = new Set<string>();
afterAll(() => {
  expect([...linked]).toContain("links.md");
  expect(NOTES.filter((name) => !menus.has(name))).toEqual(["empty.md"]);
  expect(NOTES.filter((name) => !lists.has(name))).toEqual([]);
  expect([...folded].length).toBeGreaterThan(3);
  expect([...folded]).toContain("callouts.md");
  expect([...opened]).toContain("front.md");
});

const editor = () => screen.getByRole("textbox", { name: "노트 편집기", hidden: true });
const views = () => within(screen.getByRole("group", { name: "노트 보기" }));
const choose = (name: string) => fireEvent.click(views().getByRole("button", { name }));
const toggle = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

/** Every place of the cursor that a line has. */
function visitLines(view: EditorView) {
  for (let line = 1; line <= view.state.doc.lines; line++)
    act(() => view.dispatch({ selection: { anchor: view.state.doc.line(line).to }, scrollIntoView: true }));
}

/** Goes into the first link and out of it again. Answers whether there is one. */
function visitLink(view: EditorView): boolean {
  const places = Array.from({ length: view.state.doc.length + 1 }, (_, at) => at);
  const inside = places.find((at) => linkAt(view.state, at));
  const beside = places.find((at) => !linkAt(view.state, at));
  if (inside === undefined || beside === undefined) return false;
  const bubble = () => view.dom.querySelector(".cm-note-bubble");
  act(() => view.dispatch({ selection: { anchor: inside } }));
  expect(bubble()).not.toBeNull();
  act(() => view.dispatch({ selection: { anchor: beside } }));
  expect(bubble()).toBeNull();
  return true;
}

/** Opens the list of blocks at the first [+], and searches in it. Answers whether there was one to open. */
async function visitList(view: EditorView): Promise<boolean> {
  const field = () => screen.queryByRole("combobox", { name: "넣을 블록 찾기" });
  for (let line = 1; line <= view.state.doc.lines && !field(); line++) {
    const clientY = view.documentTop + view.lineBlockAt(view.state.doc.line(line).from).top + 1;
    fireEvent.pointerMove(view.contentDOM, { pointerId: 1, clientY });
    act(() => screen.getByTitle("블록 넣기").click());
  }
  const input = field();
  if (!input) return false;
  fireEvent.input(input, { target: { value: "제목" } });
  fireEvent.keyDown(input, { key: "ArrowDown" });
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent("제목 2단계");
  fireEvent.keyDown(input, { key: "Escape" });
  expect(field()).toBeNull();
  return true;
}

/** Folds every heading and callout, goes over the note, and unfolds them. Answers whether there was one. */
function visitFolds(view: EditorView): boolean {
  const buttons = () => [...view.dom.querySelectorAll<HTMLElement>(".cm-note-fold")];
  const unfold = () => {
    const remaining = () => hiddenFolds(view.state).map(({ at }) => at);
    for (let pass = 0; pass < view.state.doc.lines; pass++) {
      const before = remaining();
      if (!before.length) return;
      for (const button of buttons()) if (button.isConnected && button.ariaLabel === "펴기") fireEvent.click(button);
      const after = new Set(remaining());
      if (before.every((at) => after.has(at))) break;
    }
    expect(remaining(), "folds still hidden").toEqual([]);
  };
  if (!buttons().length) return false;
  act(() => view.dispatch({ selection: { anchor: 0 } }));
  // A callout may be folded in the file.
  unfold();
  // From the last one up: each of them is on the screen when it is folded.
  for (const button of buttons().reverse()) if (button.isConnected) fireEvent.click(button);
  expect(hiddenFolds(view.state)).not.toEqual([]);
  visitLines(view);
  for (const key of ["ArrowDown", "ArrowUp", "End", "ArrowRight", "ArrowLeft"])
    for (const { from } of hiddenFolds(view.state)) {
      act(() => view.dispatch({ selection: { anchor: from } }));
      fireEvent.keyDown(view.contentDOM, { key });
    }
  act(() => view.dispatch({ selection: { anchor: 0 } }));
  unfold();
  return true;
}

/** Opens the properties with a click, and closes them again. Answers whether there are any. */
function visitProperties(view: EditorView): boolean {
  act(() => view.dispatch({ selection: { anchor: view.state.doc.length } }));
  const line = view.dom.querySelector(".cm-note-properties");
  if (!line) return false;
  fireEvent.click(line);
  expect(drawnAt(view.state, 0)).toBeNull();
  act(() => view.dispatch({ selection: { anchor: view.state.doc.length } }));
  expect(drawnAt(view.state, 0)).not.toBeNull();
  return true;
}

/** Goes over every line with the pointer, and presses the last handle there is. Answers whether its menu opened. */
async function visitBlocks(view: EditorView): Promise<boolean> {
  const { doc } = view.state;
  const menu = () => document.querySelector("[role=menu]");
  for (let line = doc.lines; line > 0; line--) {
    const pointer = { pointerId: 1, clientY: view.documentTop + view.lineBlockAt(doc.line(line).from).top + 1 };
    fireEvent.pointerMove(view.contentDOM, pointer);
    if (menu()) continue;
    fireEvent.pointerDown(screen.getByTitle("누르면 블록 메뉴, 끌면 옮기기"), pointer);
    fireEvent.pointerUp(document, pointer);
  }
  const opened = menu();
  if (!opened) return false;
  fireEvent.keyDown(opened, { key: "Escape" });
  await waitFor(() => expect(menu()).toBeNull());
  return true;
}

test.each(NOTES)("looking at %s writes nothing", async (name) => {
  const text = textOf(name);
  const wire = new NotesWire();
  wire.docs.write(noteKey("a.md"), text);
  wire.handlers["notes.render"] = () => ({ html: '<span data-at="0"></span>\n<p>그린 글</p>', mermaid: [] });
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId="main" />
        <NoteView path="a.md" onOpen={() => {}} />
        <ToastHost />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
  const view = EditorView.findFromDOM(editor()) as EditorView;
  const first = view.state.doc;
  expect(first.toString()).toBe(text);
  const update = vi.spyOn(view, "update");
  act(() => void forceParsing(view, view.state.doc.length, 5000));

  for (let round = 0; round < 3; round++) {
    choose("편집");
    visitLines(view);
    if (visitLink(view)) linked.add(name);
    if (visitFolds(view)) folded.add(name);
    if (visitProperties(view)) opened.add(name);
    if (!round && (await visitBlocks(view))) menus.add(name);
    if (!round && (await visitList(view))) lists.add(name);
    choose("원문");
    visitLines(view);
    toggle("미리보기 분할");
    choose("읽기");
    await screen.findByRole("region", { name: "읽기" });
    await waitFor(() => expect(screen.getByRole("region", { name: "읽기" })).toHaveTextContent("그린 글"));
    toggle("넓게 보기");
  }
  choose("편집");
  await act(async () => useDocuments.getState().settled());

  expect(update).toHaveBeenCalled();
  expect(update.mock.calls.flatMap(([transactions]) => transactions).filter((tr) => tr.docChanged)).toEqual([]);
  expect(view.state.doc).toBe(first);
  expect(useDocuments.getState().find(noteKey("a.md"))).toMatchObject({ editSeq: 0, state: "Clean" });
  expect(wire.docs.count("documents.save")).toBe(0);
  expect(wire.docs.count("documents.journal")).toBe(0);
});
