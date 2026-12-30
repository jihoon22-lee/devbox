import { undo, undoDepth } from "@codemirror/commands";
import { Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../rpc/client";
import { jsonFrame } from "../../rpc/frame";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider, useToasts } from "../../ui";
import { PaneContext } from "../../workbench/pane";
import { useAgentsUi } from "../agents/ui";
import { keyId, memoryJournal, type OfflineJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import { requestPlace } from "./notePlace";
import { useNoteViews } from "./noteViews";
import { NotesSession } from "./session";
import { databasePage, drawLines, NotesWire } from "./test-wire";
// Finish the editor module transform before timing the actual ready state.
import "./NoteBody";

// The preview imports libraries that probe canvas. This fixture measures only DOM boxes.
vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const NOTE = "# 처음\n- [ ] 하나\n- [x] 둘\n- [ ] 셋\n글";
/** 100 px of a page whose blocks are 40 px high, one under the other. */
const PAGE = 100;
const BLOCK = 40;
/** How far a diagram drawn late above the blocks pushed them down. */
let pushed = 0;

let wire: NotesWire;
/** One for the test: another one would begin the session anew. */
let journal: OfflineJournal;
/** The answers still to give, in the order they were asked for. */
let waiting: {
  text: string;
  path: string;
  answer(value?: unknown): Promise<void>;
  fail(error: RpcError): Promise<void>;
}[];

beforeEach(() => {
  vi.spyOn(window, "scrollBy").mockImplementation(() => {});
  localStorage.clear();
  useNoteViews.setState({ modes: {}, failed: {}, last: "read", wide: false });
  useToasts.setState({ items: [] });
  waiting = [];
  pushed = 0;
  wire = new NotesWire();
  journal = memoryJournal();
  wire.handlers["notes.render"] = drawLines;
  wire.docs.write(noteKey("a.md"), NOTE);
  wire.docs.write(noteKey("b.md"), "다른 글");
  // jsdom has no layout: this is all that the reading view asks of one.
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(PAGE);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(PAGE);
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const page = this.closest('[aria-label="읽기"]');
    if (!page || page === this) return new DOMRect(0, 0, 300, page ? PAGE : 0);
    const blocks = [...(page.querySelector('[data-preview=""]')?.children ?? [])];
    const top = pushed + blocks.findIndex((block) => block.contains(this)) * BLOCK;
    return new DOMRect(0, top - page.scrollTop, 300, BLOCK);
  });
});
afterEach(cleanup);

/** From now on each request waits until the test answers it. */
function hold() {
  wire.handlers["notes.render"] = (params) =>
    new Promise((resolve, reject) => {
      const settled = (end: () => void) =>
        act(async () => {
          end();
          await new Promise((done) => setTimeout(done, 10));
        });
      waiting.push({
        ...(params as { text: string; path: string }),
        answer: (value = drawLines(params)) => settled(() => resolve(value)),
        fail: (error) => settled(() => reject(error)),
      });
    });
}
const asked = (count: number) => waitFor(() => expect(waiting).toHaveLength(count));

const screenOf = (path: string) => (
  <TooltipProvider>
    <RpcProvider client={wire.client}>
      <NotesSession journal={journal} windowId="main" />
      <NoteView path={path} onOpen={() => {}} />
      <ToastHost />
    </RpcProvider>
  </TooltipProvider>
);
const page = () => screen.getByRole("region", { name: "읽기" });
const box = (name: string) => within(page()).getByRole<HTMLInputElement>("checkbox", { name });
const editor = () => screen.getByRole("textbox", { name: "노트 편집기", hidden: true });
const textOf = (path = "a.md") => useDocuments.getState().find(noteKey(path))?.text;
const viewOf = () => EditorView.findFromDOM(editor()) as EditorView;

async function open() {
  const view = render(screenOf("a.md"));
  await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "false"));
  return view;
}
test("renaming an open database transfers the query and keeps its host and undo history", async () => {
  useNoteViews.setState({ last: "edit" });
  wire.docs.write(noteKey("a.md"), '글\n~~~devbox-db\n{"id":"ops"}\n~~~');
  wire.handlers["notes.database_view"] = ({ at, view }) => databasePage((at as { path: string }).path, view);
  const result = await open();
  await screen.findByRole("grid");
  const view = viewOf();
  act(() => view.dispatch({ changes: { from: 0, insert: "앞" }, userEvent: "input.type" }));
  const before = view.state;
  const original = editor().querySelector("[data-database-host]");
  const to = noteKey("sub/a.md");
  await act(async () => {
    await useDocuments.getState().settled();
    wire.docs.move(noteKey("a.md"), to);
    wire.emit("documents.moved", { from: noteKey("a.md"), to });
    await useDocuments.getState().settled();
    result.rerender(screenOf(to.path));
  });
  await waitFor(() => expect(wire.requests("notes.database_view").at(-1)).toMatchObject({ at: { path: to.path } }));
  await screen.findByRole("grid");
  expect(editor().querySelectorAll("[data-database-host]")).toHaveLength(1);
  expect(editor().querySelector("[data-database-host]")).toBe(original);
  expect(viewOf().state.doc).toBe(before.doc);
  expect(undoDepth(viewOf().state)).toBe(undoDepth(before));
});

async function openDrawn() {
  const view = await open();
  await within(page()).findByRole("heading", { name: "처음" });
  return view;
}
/** The note as another program writes it. */
const outside = (text: string) =>
  act(async () => {
    wire.emit("documents.changed", { key: noteKey("a.md"), rev: wire.docs.write(noteKey("a.md"), text) });
    await useDocuments.getState().settled();
  });

test("a note opened to be read is blank until its drawing is there, never the editor", async () => {
  hold();
  await open();
  await asked(1);
  expect(page()).toHaveTextContent(/^$/);
  expect(editor()).not.toBeVisible();
  await waiting[0]?.answer();
  expect(page()).toHaveTextContent("처음 하나 둘 셋 글");
  expect(editor()).not.toBeVisible();
});

test.each(["late response", "reconnect"])("leaving the reader cancels only the pending render (%s)", async (after) => {
  hold();
  await open();
  await asked(1);
  const first = wire.sent.find(({ method }) => method === "notes.render")!;
  const send = vi.spyOn(wire, "send");
  fireEvent.click(screen.getByRole("button", { name: "원문" }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "읽기" })).toBeNull());
  expect(send).toHaveBeenCalledWith(jsonFrame({ type: "cancel", id: first.id }));
  if (after === "reconnect") {
    await act(async () => wire.close());
    await act(async () => wire.connect());
  }
  fireEvent.click(screen.getByRole("button", { name: "읽기" }));
  await asked(2);
  const next = wire.sent.findLast(({ method }) => method === "notes.render")!;
  expect(send).not.toHaveBeenCalledWith(jsonFrame({ type: "cancel", id: next.id }));
  await waiting[1]!.answer();
  expect(page()).toHaveTextContent("처음");
  if (after === "late response") await waiting[0]!.answer({ html: "<p>지난 결과</p>", mermaid: [] });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(page()).toHaveTextContent("처음");
  expect(page()).not.toHaveTextContent("지난 결과");
});

test("a drawing that comes when another note is shown is dropped", async () => {
  hold();
  const view = await open();
  await asked(1);
  view.rerender(screenOf("b.md"));
  await asked(2);
  expect(waiting.map(({ path }) => path)).toEqual(["a.md", "b.md"]);
  await waiting[1]?.answer();
  expect(page()).toHaveTextContent("다른 글");
  await waiting[0]?.answer();
  expect(page()).toHaveTextContent(/^다른 글$/);
});

async function move(view: Awaited<ReturnType<typeof open>>, old: string, path: string, rev = "2") {
  const from = noteKey(old);
  const to = noteKey(path);
  await act(async () => {
    wire.docs.move(from, to);
    wire.emit("documents.moved", { from, to }, rev);
    await useDocuments.getState().settled();
    view.rerender(screenOf(path));
  });
}

test("of two answers in the wrong order the one asked for last stays", async () => {
  hold();
  const view = await open();
  await asked(1);
  // A new name asks again at once: relative pictures are found from it.
  await move(view, "a.md", "sub/a.md");
  await asked(2);
  await waiting[1]?.answer({ html: "<p>나중 것</p>", mermaid: [] });
  await waiting[0]?.answer({ html: "<p>먼저 것</p>", mermaid: [] });
  expect(page()).toHaveTextContent(/^나중 것$/);
});

test("a moved note waits for its own links and boxes and keeps the reading position through a retry", async () => {
  const drawing = drawLines({ text: NOTE });
  drawing.html += '<a href="b.md">다음</a><img alt="그림" src="data:image/png;base64,AAAA">';
  wire.handlers["notes.render"] = () => drawing;
  wire.handlers["notes.resolve"] = () => ({ paths: ["sub/b.md"], ambiguous: false });
  const view = await openDrawn();
  const id = useDocuments.getState().find(noteKey("a.md"))?.id;
  expect(box("하나")).toBeEnabled();
  page().scrollTop = 2 * BLOCK;
  hold();
  await move(view, "a.md", "sub/a.md");
  await asked(1);
  expect(useDocuments.getState().find(noteKey("sub/a.md"))?.id).toBe(id);
  expect(page().querySelector("input, a, img")).toBeNull();
  // jsdom does not clamp the offset when the page is emptied.
  page().scrollTop = 0;
  await waiting[0]!.fail(new RpcError("notes.too_large", { limit: 1 }));
  expect(page()).toHaveTextContent(/^$/);
  fireEvent.click(within(await screen.findByRole("alert")).getByRole("button", { name: "다시 시도" }));
  await asked(2);
  expect(waiting.map(({ path }) => path)).toEqual(["sub/a.md", "sub/a.md"]);
  await waiting[1]!.answer(drawing);
  expect(page().scrollTop).toBe(2 * BLOCK);
  fireEvent.click(within(page()).getByRole("link", { name: "다음" }));
  expect(wire.requests("notes.resolve")).toEqual([{ from: "sub/a.md", kind: "md", target: "b.md" }]);
  fireEvent.click(box("하나"));
  expect(textOf("sub/a.md")).toBe(NOTE.replace("[ ] 하나", "[x] 하나"));
});

test("moving back before the answer does not revive an old drawing or carry a failure to another path", async () => {
  const view = await openDrawn();
  hold();
  await move(view, "a.md", "sub/a.md");
  await asked(1);
  await move(view, "sub/a.md", "a.md", "3");
  await asked(2);
  await waiting[0]!.answer();
  expect(page()).toHaveTextContent(/^$/);
  await waiting[1]!.fail(new RpcError("notes.too_large", { limit: 1 }));
  await screen.findByRole("alert");
  await move(view, "a.md", "sub/a.md", "4");
  await asked(3);
  expect(screen.queryByRole("alert")).toBeNull();
  await waiting[2]!.answer();
  expect(box("하나")).toBeEnabled();
});

test("the boxes of a drawing that is older than the note are off until the next one", async () => {
  await openDrawn();
  hold();
  expect(box("하나")).toBeEnabled();
  await outside(`새 줄\n${NOTE}`);
  await asked(1);
  expect(page()).not.toHaveTextContent("새 줄");
  expect(box("하나")).toBeDisabled();
  expect(box("하나")).toHaveAttribute("title", "");
  fireEvent.click(box("하나"));
  expect(textOf()).toBe(`새 줄\n${NOTE}`);
  await waiting[0]?.answer();
  expect(page()).toHaveTextContent("새 줄");
  expect(box("하나")).toBeEnabled();
});

test("a box that is not one in the note goes back", async () => {
  wire.handlers["notes.render"] = () => ({
    html: '<span data-at="0"></span>\n<ul><li><span data-task="0:0"></span>\n하나</li></ul>',
    mermaid: [],
  });
  await open();
  await waitFor(() => expect(box("하나")).toBeEnabled());
  fireEvent.click(box("하나"));
  expect(box("하나")).not.toBeChecked();
  expect(textOf()).toBe(NOTE);
});

test("a box pressed at the moment the note is taken goes back, and then says why it is off", async () => {
  await openDrawn();
  const { leaseId } = useDocuments.getState().find(noteKey("a.md")) ?? {};
  await wire.docs.call("documents.take", { key: noteKey("a.md"), windowId: "peer" });
  // The store knows it, the page is not drawn again yet.
  const pressed = vi.fn(() => box("하나").click());
  const off = useDocuments.subscribe(({ find }) => {
    if (find(noteKey("a.md"))?.state !== "ReadOnly" || pressed.mock.calls.length) return;
    expect(box("하나").disabled).toBe(false);
    pressed();
  });
  await act(async () => {
    wire.emit("documents.lease_lost", { key: noteKey("a.md"), leaseId: leaseId ?? "" });
    await useDocuments.getState().settled();
  });
  off();
  expect(pressed).toHaveBeenCalled();
  expect(box("하나")).not.toBeChecked();
  expect(textOf()).toBe(NOTE);
  expect(box("하나")).toBeDisabled();
  expect(box("하나").title).toBe("다른 창에서 편집 중입니다. [여기로 가져오기]를 먼저 누르세요.");
});

test("a box pressed at the moment another program changed the note goes back, also when it still is a box there", async () => {
  await openDrawn();
  const pressed = vi.fn(() => box("하나").click());
  // The store has the new text, the page is not drawn again yet.
  const off = useDocuments.subscribe(({ find }) => {
    if (find(noteKey("a.md"))?.text === NOTE || pressed.mock.calls.length) return;
    expect(box("하나").disabled).toBe(false);
    pressed();
  });
  await outside(`${NOTE} 더`);
  off();
  expect(pressed).toHaveBeenCalled();
  expect(box("하나")).not.toBeChecked();
  expect(textOf()).toBe(`${NOTE} 더`);
  expect(viewOf().state.doc.toString()).toBe(`${NOTE} 더`);
});

test("a box pressed while a syllable is composed in the note goes back", async () => {
  await openDrawn();
  fireEvent.compositionStart(editor());
  fireEvent.click(box("하나"));
  expect(box("하나")).not.toBeChecked();
  expect(textOf()).toBe(NOTE);
  fireEvent.compositionEnd(editor());
  await act(() => new Promise((done) => setTimeout(done, 10)));
  fireEvent.click(box("하나"));
  expect(textOf()).toBe(NOTE.replace("[ ] 하나", "[x] 하나"));
});

test("three boxes in a row change one letter each and draw nothing again", async () => {
  await openDrawn();
  const before = page().querySelector("h1");
  for (const name of ["하나", "둘", "셋"]) fireEvent.click(box(name));
  expect(textOf()).toBe("# 처음\n- [x] 하나\n- [ ] 둘\n- [x] 셋\n글");
  expect([box("하나").checked, box("둘").checked, box("셋").checked]).toEqual([true, false, true]);
  await waitFor(() => expect(wire.docs.files.get(keyId(noteKey("a.md")))?.text).toBe(textOf()));
  await act(() => new Promise((done) => setTimeout(done, 400)));
  expect(wire.requests("notes.render")).toHaveLength(1);
  expect(page().querySelector("h1")).toBe(before);
  for (const name of ["하나", "둘", "셋"]) expect(box(name)).toBeEnabled();
  // Each is a step of its own for the undo.
  act(() => void undo(viewOf()));
  expect(textOf()).toBe("# 처음\n- [x] 하나\n- [ ] 둘\n- [ ] 셋\n글");
});

test("what is read stays where it is when another window writes above it", async () => {
  await openDrawn();
  // The third block is at the top.
  page().scrollTop = 2 * BLOCK;
  await outside(`위에\n두 줄\n${NOTE}`);
  await waitFor(() => expect(page()).toHaveTextContent("두 줄"));
  expect(page().scrollTop).toBe(4 * BLOCK);
});

test("a heading asked for is brought near the top, and pressed in the outline as well", async () => {
  wire.docs.write(noteKey("a.md"), `가\n나\n다\n${NOTE}\n# 끝`);
  await openDrawn();
  act(() => requestPlace("a.md", { heading: "처음" }));
  await waitFor(() => expect(page().scrollTop).toBe(3 * BLOCK - 8));
  if (!screen.queryByRole("navigation", { name: "목차" }))
    fireEvent.click(screen.getByRole("button", { name: "목차" }));
  fireEvent.click(await screen.findByRole("button", { name: "끝" }));
  expect(page().scrollTop).toBe(8 * BLOCK - 8);
});

test("the editor goes to the line that was read, also right after a late diagram pushed it down", async () => {
  await openDrawn();
  act(() => requestPlace("a.md", { heading: "처음" }));
  const sent = vi.spyOn(viewOf(), "update");
  // The browser has not told of the new sizes yet.
  pushed = 90;
  fireEvent.click(screen.getByRole("button", { name: "편집" }));
  const places = sent.mock.calls
    .flatMap(([transactions]) => transactions.flatMap(({ effects }) => effects))
    .flatMap(({ value }) => (value?.range ? [{ pos: value.range.head, y: value.yMargin }] : []));
  expect(places).toEqual([{ pos: 0, y: 8 }]);
});

test("without marks the note is read from the top, without boxes, and its headings are not known", async () => {
  wire.handlers["notes.render"] = () => ({ html: "<h1>처음</h1><ul><li>하나</li></ul>", mermaid: [] });
  await openDrawn();
  expect(screen.queryByRole("checkbox")).toBeNull();
  expect(page().scrollTop).toBe(0);
  if (!screen.queryByRole("navigation", { name: "목차" }))
    fireEvent.click(screen.getByRole("button", { name: "목차" }));
  fireEvent.click(await screen.findByRole("button", { name: "처음" }));
  expect(
    await screen.findByText(
      "읽기 보기에서는 이 노트의 제목 자리를 알 수 없습니다. 편집이나 원문 보기에서 눌러 주세요.",
    ),
  ).toBeInTheDocument();
});

test("a note too deep to draw says so and is drawn on [다시 시도]", async () => {
  hold();
  await open();
  await asked(1);
  await waiting[0]?.fail(new RpcError("notes.too_large", { limit: 1 }));
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(/^노트가 너무 크거나 복잡해 처리하지 못했습니다\./);
  // Its headings are listed all the same, and there is nothing to bring one of them to the top of.
  if (!screen.queryByRole("navigation", { name: "목차" }))
    fireEvent.click(screen.getByRole("button", { name: "목차" }));
  fireEvent.click(await screen.findByRole("button", { name: "처음" }));
  expect(await screen.findByText(/^읽기 보기에서는 이 노트의 제목 자리를 알 수 없습니다\./)).toBeInTheDocument();
  fireEvent.click(within(alert).getByRole("button", { name: "다시 시도" }));
  await asked(2);
  await waiting[1]?.answer();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(page()).toHaveTextContent("처음");
});

test("a new task gets the blocks selected in what is read, not what is selected in the hidden editor", async () => {
  await openDrawn();
  const press = () => {
    fireEvent.click(screen.getByRole("button", { name: "에이전트 작업 만들기" }));
    const { draft, setCreating } = useAgentsUi.getState();
    setCreating(false);
    return draft;
  };
  act(() => viewOf().dispatch({ selection: { anchor: 2, head: 4 } }));
  document.getSelection()?.removeAllRanges();
  expect(press()).toEqual({ prompt: NOTE, truncated: false, note: { title: "a", whole: true } });
  document.getSelection()?.selectAllChildren(within(page()).getByRole("heading", { name: "처음" }));
  expect(press()).toEqual({ prompt: "# 처음", truncated: false, note: { title: "a", whole: false } });
  fireEvent.click(screen.getByRole("button", { name: "원문" }));
  await waitFor(() => expect(editor()).toBeVisible());
  act(() => viewOf().dispatch({ selection: { anchor: 2, head: 4 } }));
  expect(press()).toEqual({ prompt: "처음", truncated: false, note: { title: "a", whole: false } });
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a new task made in the middle of a syllable gets it, and the note keeps it", async () => {
  await openDrawn();
  fireEvent.click(screen.getByRole("button", { name: "원문" }));
  await waitFor(() => expect(editor()).toBeVisible());
  fireEvent.compositionStart(editor());
  act(() => viewOf().dispatch({ changes: { from: NOTE.length, insert: "하" }, userEvent: "input.type.compose" }));
  fireEvent.click(screen.getByRole("button", { name: "에이전트 작업 만들기" }));
  expect(useAgentsUi.getState().draft?.prompt).toBe(`${NOTE}하`);
  useAgentsUi.getState().setCreating(false);
  fireEvent.compositionEnd(editor());
  await act(() => new Promise((done) => setTimeout(done, 10)));
  expect(textOf()).toBe(`${NOTE}하`);
  expect(viewOf().state.doc.toString()).toBe(`${NOTE}하`);
});

test.each(["원문", "편집"])("only scrolls the visible editor when returning from reading to %s", async (name) => {
  await openDrawn();
  const switchToEditor = async () => {
    fireEvent.click(screen.getByRole("button", { name }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "읽기" })).toBeNull());
  };
  await switchToEditor();
  const before = viewOf().state.doc;
  const scroll = vi.spyOn(EditorView, "scrollIntoView");
  fireEvent.click(screen.getByRole("button", { name: "읽기" }));
  await screen.findByRole("region", { name: "읽기" });
  expect(scroll.mock.calls.some(([, options]) => options?.y === "start")).toBe(false);
  await switchToEditor();
  expect(scroll.mock.calls.some(([, options]) => options?.y === "start")).toBe(true);
  expect(viewOf().state.doc).toBe(before);
});

test("a large unchanged note reuses one drawing across mode switches, never across edits", async () => {
  const first = "# 처음\n\n" + "긴 본문\n".repeat(4_000);
  wire.docs.write(noteKey("a.md"), first);
  wire.handlers["notes.render"] = () => ({ html: '<span data-at="0"></span>\n<h1>처음</h1>', mermaid: [] });
  await openDrawn();
  const change = async (name: "원문" | "읽기") => {
    fireEvent.click(screen.getByRole("button", { name }));
    if (name === "읽기") await screen.findByRole("region", { name });
    else await waitFor(() => expect(screen.queryByRole("region", { name: "읽기" })).toBeNull());
  };
  await change("원문");
  const build = vi.spyOn(Text, "of");
  await change("읽기");
  expect(build.mock.calls.some(([lines]) => lines.length === viewOf().state.doc.lines)).toBe(false);
  build.mockRestore();
  expect(wire.requests("notes.render")).toHaveLength(1);
  await change("원문");
  act(() => viewOf().dispatch({ changes: { from: 0, insert: "바뀜\n" } }));
  await change("읽기");
  expect(wire.requests("notes.render")).toHaveLength(2);
  expect(textOf()).toBe("바뀜\n" + first);
});

test("an unchanged large note checks its pictures without resending the text", async () => {
  wire.docs.write(noteKey("a.md"), "# 처음\n![그림](pic.png)\n" + "x".repeat(64 * 1024));
  const html = '<h1>처음</h1><img alt="그림" src="data:image/png;base64,AAAA">';
  wire.handlers["notes.render"] = () => ({ html, mermaid: [], imageToken: "opaque" });
  wire.handlers["notes.images_current"] = () => ({ current: true });
  await openDrawn();
  fireEvent.click(screen.getByRole("button", { name: "원문" }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "읽기" })).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "읽기" }));
  await waitFor(() => expect(wire.requests("notes.images_current")).toHaveLength(1));
  expect(wire.requests("notes.render")).toHaveLength(1);
  expect(wire.requests("notes.render")[0]?.checkImages).toBe(true);
  expect(wire.requests("notes.images_current")[0]).toEqual({ path: "a.md", token: "opaque" });
  expect(within(page()).getByRole("img", { name: "그림" })).toBeInTheDocument();
});

test("a successful revalidation clears the error even for identical pictures", async () => {
  const source = "# 처음\n![그림](local.png)\n" + "가".repeat(17_000);
  wire.docs.write(noteKey("a.md"), source);
  const drawing = { html: '<span data-at="0"></span>\n<h1>처음</h1>', mermaid: [] };
  wire.handlers["notes.render"] = () => drawing;
  await openDrawn();
  hold();
  fireEvent.click(screen.getByRole("button", { name: "원문" }));
  await waitFor(() => expect(screen.queryByRole("region", { name: "읽기" })).toBeNull());
  fireEvent.click(screen.getByRole("button", { name: "읽기" }));
  await asked(1);
  await waiting[0]?.fail(new RpcError("notes.too_large", { limit: 1 }));
  const alert = await screen.findByRole("alert");
  fireEvent.click(within(alert).getByRole("button", { name: "다시 시도" }));
  await asked(2);
  await waiting[1]?.answer(drawing);
  expect(screen.queryByRole("alert")).toBeNull();
  expect(page()).toHaveTextContent("처음");
});

test("a restored connection checks the drawing again for an unchanged document", async () => {
  await openDrawn();
  hold();
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await asked(1);
  await waiting[0]?.answer();
  expect(page()).toHaveTextContent("처음");
});

test("a task in a displayed note edits the offline draft and reconnects with the edited text", async () => {
  await openDrawn();
  hold();
  await act(async () => wire.close());
  fireEvent.click(box("하나"));
  const expected = NOTE.replace("[ ] 하나", "[x] 하나");
  expect(textOf()).toBe(expected);
  expect(viewOf().state.doc.toString()).toBe(expected);
  expect(box("하나")).toBeChecked();
  await waitFor(async () =>
    expect(await journal.get(noteKey("a.md"))).toMatchObject({ kind: "draft", text: expected }),
  );
  await act(async () => wire.connect());
  await asked(1);
  expect(waiting[0]?.text).toBe(expected);
  await waiting[0]?.answer();
  expect(box("하나")).toBeChecked();
});

test("an offline task stays checked when the note tab is mounted again", async () => {
  const source = NOTE + "\n" + ("긴 문단 " + "글".repeat(260) + "\n").repeat(360);
  wire.docs.write(noteKey("a.md"), source);
  const pane = { id: 7821, active: true, holdsFocus: () => true };
  const tab = (active: boolean) => (
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={journal} windowId="main" />
        <PaneContext.Provider value={pane}>{active && <NoteView path="a.md" onOpen={() => {}} />}</PaneContext.Provider>
      </RpcProvider>
    </TooltipProvider>
  );
  const view = render(tab(true));
  await waitFor(() => expect(box("하나")).toBeEnabled());
  expect(page().querySelector("[data-resting]")).not.toBeNull();
  await act(async () => wire.close());
  fireEvent.click(box("하나"));
  const expected = source.replace("[ ] 하나", "[x] 하나");
  expect(textOf() === expected).toBe(true);
  view.rerender(tab(false));
  view.rerender(tab(true));
  const again = within(page()).queryByRole<HTMLInputElement>("checkbox", { name: "하나" });
  expect(again?.checked).toBe(true);
  expect(textOf() === expected).toBe(true);
  expect(wire.requests("notes.render")).toHaveLength(1);
  fireEvent.click(again!);
  expect(textOf() === source).toBe(true);
});
