import { readdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { forceParsing } from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider } from "../../ui";
import { useAgentsUi } from "../agents/ui";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { drawnAt, hiddenFolds } from "./editor/blocks";
import { linkAt } from "./editor/links";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import { NotesSession } from "./session";
import { databasePage, NotesWire } from "./test-wire";
// Prepare the real editor before checking that viewing a note never writes to it.
import "./NoteBody";

// jsdom has no canvas or window scrolling. The browser tests cover both.
vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

// This test observes transactions. Actual Mermaid layout is exercised in the browser.
vi.mock("mermaid", () => ({
  default: { initialize() {}, render: async () => ({ svg: "<svg><text>그림</text></svg>" }) },
}));

const AWKWARD = resolve(__dirname, "../../../../crates/notes/tests/fixtures/awkward");
const NOTES = [...readdirSync(AWKWARD).filter((name) => name.endsWith(".md")), "row-panel"];
/** The text of the file as the editor has it: no byte order mark, one kind of line end. */
const textOf = (name: string) =>
  readFileSync(resolve(AWKWARD, name), "utf8")
    .replace(/^\uFEFF/, "")
    .replace(/\r\n?/g, "\n");

beforeEach(() => {
  vi.spyOn(window, "scrollBy").mockImplementation(() => {});
  localStorage.clear();
  // Else CodeMirror finds every line flat, and the pointer is always over the same one.
  const { getBoundingClientRect } = Element.prototype;
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    return this.classList.contains("cm-line") ? new DOMRect(0, 0, 600, 14) : getBoundingClientRect.call(this);
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const editor = () => screen.getByRole("textbox", { name: "노트 편집기", hidden: true });

/** Every place of the cursor that a line has. */
function visitLines(view: EditorView) {
  act(() => {
    for (let line = 1; line <= view.state.doc.lines; line++)
      view.dispatch({ selection: { anchor: view.state.doc.line(line).to }, scrollIntoView: true });
  });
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
function visitList(view: EditorView): boolean {
  const field = () => view.dom.querySelector<HTMLInputElement>('input[aria-label="넣을 블록 찾기"]');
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

/** Presses the last available handle. Stop as soon as its menu opens. */
async function visitBlocks(view: EditorView): Promise<boolean> {
  const { doc } = view.state;
  const menu = () => document.querySelector("[role=menu]");
  for (let line = doc.lines; line > 0 && !menu(); line--) {
    const pointer = { pointerId: 1, clientY: view.documentTop + view.lineBlockAt(doc.line(line).from).top + 1 };
    fireEvent.pointerMove(view.contentDOM, pointer);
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
  const text = name === "row-panel" ? "---\ndevbox-row: ops/a\ntags: 운영\n---\n# 행\n\n본문" : textOf(name);
  const wire = new NotesWire();
  wire.handlers["notes.database_view"] = ({ view }) => databasePage("a.md", view);
  wire.handlers["notes.row"] = () => ({
    rev: "1",
    database: "ops",
    page: { path: "ops.md", title: "운영" },
    problem: null,
    definition: { id: "ops", fieldsRev: "a", fields: [], views: [] },
    row: { id: "a", path: "a.md", title: "행", cells: {}, problem: null },
  });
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

  const views = within(screen.getByLabelText("노트 보기"));
  const choose = (name: string) => fireEvent.click(views.getByText(name, { selector: "button" }));
  const toggle = (name: string) => fireEvent.click(screen.getByLabelText(name));

  // Exercise each interaction once. Keep all three view cycles to catch writes on re-entry.
  for (let round = 0; round < 3; round++) {
    choose("편집");
    if (!round) {
      if (name === "row-panel") {
        const panel = await screen.findByRole("region", { name: "행 속성" });
        const toggle = within(panel).getByRole("button", { name: "행 속성" });
        fireEvent.click(toggle);
        expect(toggle).toHaveAttribute("aria-expanded", "false");
        fireEvent.click(toggle);
        expect(toggle).toHaveAttribute("aria-expanded", "true");
      }
      if (name === "database.md") {
        const all = await screen.findByRole("tab", { name: "전체" });
        act(() => all.focus());
        fireEvent.keyDown(all, { key: "ArrowRight" });
        await screen.findByText("행이 없습니다.");
        const empty = screen.getByRole("tab", { name: "빈 보기", selected: true });
        fireEvent.keyDown(empty, { key: "ArrowLeft" });
        const table = await screen.findByRole("grid");
        fireEvent.scroll(table, { target: { scrollTop: 200 } });
        act(() => all.focus());
        fireEvent.keyDown(all, { key: "Escape" });
        expect(view.hasFocus).toBe(true);
        expect(screen.getByText("이 페이지에 데이터베이스 블록이 둘 이상 있습니다.")).toBeInTheDocument();
      }
      if (name === "tables.md") {
        const cells = [...view.dom.querySelectorAll<HTMLElement>(".cm-note-grid [role=textbox]")];
        expect(cells.length).toBeGreaterThan(0);
        for (const cell of cells) act(() => cell.focus());
        // 표의 칸 안에서 고른 글은 세지 않는다.
        const last = cells.at(-1)!;
        document.getSelection()?.selectAllChildren(last);
        expect(document.getSelection()?.toString()).not.toBe("");
        fireEvent.click(screen.getByRole("button", { name: "에이전트 작업 만들기" }));
        expect(useAgentsUi.getState().draft).toMatchObject({ prompt: text, note: { whole: true } });
        useAgentsUi.getState().setCreating(false);
        const button = last.closest(".cm-note-grid")!.querySelector("button")!;
        fireEvent.pointerMove(button, { pointerId: 1 });
        fireEvent.mouseDown(button);
        fireEvent.click(button);
        const tableMenu = await screen.findByRole("menu", { name: "표 메뉴" });
        fireEvent.keyDown(tableMenu, { key: "Escape" });
        await waitFor(() => expect(tableMenu).not.toBeInTheDocument());
        act(() => view.focus());
      }
      visitLines(view);
      if (name === "images.md" || name === "fences.md") {
        const element = view.dom.querySelector(name === "images.md" ? ".cm-note-picture" : ".cm-note-diagram")!;
        const pos = view.posAtDOM(element);
        expect(drawnAt(view.state, pos)).not.toBeNull();
        fireEvent.click(element);
        expect(drawnAt(view.state, pos)).toBeNull();
        act(() => view.dispatch({ selection: { anchor: view.state.doc.length } }));
        expect(drawnAt(view.state, pos)).not.toBeNull();
      }
      const linked = visitLink(view);
      if (name === "links.md") expect(linked).toBe(true);
      const folded = visitFolds(view);
      if (["callouts.md", "html.md", "mixed.md", "lists.md"].includes(name)) expect(folded).toBe(true);
      const opened = visitProperties(view);
      if (name === "front.md") expect(opened).toBe(true);
      expect(await visitBlocks(view)).toBe(name !== "empty.md");
      expect(visitList(view)).toBe(true);
    }
    choose("원문");
    if (!round) visitLines(view);
    toggle("미리보기 분할");
    choose("읽기");
    const read = await screen.findByLabelText("읽기");
    await waitFor(() => expect(read).toHaveTextContent("그린 글"));
    toggle("넓게 보기");
  }
  choose("편집");
  await act(async () => useDocuments.getState().settled());

  expect(update).toHaveBeenCalled();
  expect(update.mock.calls.flatMap(([transactions]) => transactions).filter((tr) => tr.docChanged)).toEqual([]);
  expect(view.state.doc).toBe(first);
  expect(useDocuments.getState().find(noteKey("a.md"))).toMatchObject({ editSeq: 0, state: "Clean" });
  expect(wire.requests("notes.row_update")).toHaveLength(0);
  expect(wire.docs.count("documents.save")).toBe(0);
  expect(wire.docs.count("documents.journal")).toBe(0);
});
