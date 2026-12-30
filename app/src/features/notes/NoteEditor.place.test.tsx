import { forceParsing, language } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, type MockInstance, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, useToasts } from "../../ui";
import { memoryJournal, type OfflineJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { useOpenDocument } from "../documents/useOpenDocument";
import { editLayer } from "./editor";
import { hiddenFolds } from "./editor/blocks";
import { foldAt, folding } from "./editor/folds";
import { noteHost } from "./editor/guard";
import { placed } from "./editor/touch";
import { noteLanguage } from "./markdown/language";
import { NoteEditor } from "./NoteEditor";
import { noteKey } from "./notePaths";
import { requestPlace, usePlaces } from "./notePlace";
import { takeMade, useNoteViews } from "./noteViews";
import { NotesSession } from "./session";
import { NotesWire } from "./test-wire";

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const TEXT = "# 첫째\n\n본문\n\n## 둘째\n\n끝\n";
let wire: NotesWire;
let journal: OfflineJournal;
let scrolled: MockInstance<typeof EditorView.scrollIntoView>;

function Open({ path, layer }: { path: string; layer?: Extension }) {
  useOpenDocument(noteKey(path), { kind: "note" });
  return <NoteEditor path={path} candidates={[]} layer={layer} />;
}
beforeEach(() => {
  wire = new NotesWire();
  journal = memoryJournal();
  wire.docs.write(noteKey("a.md"), TEXT);
  usePlaces.setState({ places: {} });
  useToasts.setState({ items: [] });
  scrolled = vi.spyOn(EditorView, "scrollIntoView");
});
afterEach(cleanup);

const Session = ({ path, layer }: { path: string; layer?: Extension }) => (
  <RpcProvider client={wire.client}>
    <NotesSession journal={journal} windowId="main" />
    <Open path={path} layer={layer} />
    <ToastHost />
  </RpcProvider>
);
const show = (path = "a.md", layer?: Extension) => render(<Session path={path} layer={layer} />);

test("a place asked before the note shows is gone to when its text is there, and only once", async () => {
  requestPlace("a.md", { heading: "둘째" });
  show();
  await waitFor(() => expect(scrolled).toHaveBeenCalledWith(TEXT.indexOf("## 둘째"), { y: "start" }));
  expect(usePlaces.getState().places).toEqual({});
  expect(scrolled).toHaveBeenCalledTimes(1);
  expect(useToasts.getState().items).toEqual([]);
});

test("a place in folded text is unfolded, and any other leaves the cursor and the folds", async () => {
  show("a.md", editLayer);
  const content = await screen.findByRole("textbox", { name: "노트 편집기" });
  await waitFor(() => expect(content).toHaveAttribute("aria-readonly", "false"));
  const view = EditorView.findFromDOM(content)!;
  act(() => void forceParsing(view, TEXT.length, 5000));
  act(() => view.dispatch(folding(view.state, foldAt(view.state, 0)!, true)));
  expect(hiddenFolds(view.state)).toHaveLength(1);
  act(() => requestPlace("a.md", { heading: "첫째" }));
  await waitFor(() => expect(scrolled).toHaveBeenCalledWith(0, { y: "start" }));
  expect(view.state.selection.main.head).toBe(2);
  expect(hiddenFolds(view.state)).toHaveLength(1);
  act(() => requestPlace("a.md", { heading: "둘째" }));
  await waitFor(() => expect(scrolled).toHaveBeenCalledWith(TEXT.indexOf("## 둘째"), { y: "start" }));
  expect(view.state.selection.main.head).toBe(TEXT.indexOf("## 둘째"));
  expect(hiddenFolds(view.state)).toEqual([]);
});

async function withFoldedHeadings() {
  wire.docs.write(noteKey("a.md"), TEXT.trimEnd());
  const { rerender } = show("a.md", editLayer);
  const content = await screen.findByRole("textbox", { name: "노트 편집기" });
  await waitFor(() => expect(content).toHaveAttribute("aria-readonly", "false"));
  const view = EditorView.findFromDOM(content)!;
  act(() => void forceParsing(view, view.state.doc.length, 5000));
  for (const at of [TEXT.indexOf("##"), 0])
    act(() => view.dispatch(folding(view.state, foldAt(view.state, at)!, true)));
  expect(hiddenFolds(view.state)).toMatchObject([{ at: 0, to: TEXT.length - 1 }]);
  return { view, rerender };
}

test.each(["another tab", "source"])("a multiline hit stays visible after returning from %s", async (away) => {
  wire.docs.write(noteKey("b.md"), "다른 노트");
  const { view, rerender } = await withFoldedHeadings();
  const { doc } = view.state;
  const selection = { anchor: 2, head: doc.length };
  const found = { atUtf16: selection.anchor, text: TEXT.trimEnd().slice(selection.anchor) };
  act(() => requestPlace("a.md", { found }, null));
  await waitFor(() => expect(view.state.selection.main.toJSON()).toEqual(selection));
  expect(hiddenFolds(view.state)).toEqual([]);

  if (away === "another tab") {
    rerender(<Session path="b.md" layer={editLayer} />);
    await waitFor(() => expect(view.state.doc.toString()).toBe("다른 노트"));
  } else {
    rerender(<Session path="a.md" />);
    expect(view.contentDOM.querySelector(".cm-note-fold")).toBeNull();
  }
  rerender(<Session path="a.md" layer={editLayer} />);
  expect(view.state.doc).toBe(doc);
  expect(view.state.selection.main.toJSON()).toEqual(selection);
  expect(hiddenFolds(view.state)).toEqual([]);
  expect(view.contentDOM).toHaveTextContent("끝");

  // The same range selected normally must not reuse the search drawing.
  act(() => view.dispatch({ selection, userEvent: "select" }));
  expect(hiddenFolds(view.state)).toMatchObject([{ at: 0 }]);
  rerender(<Session path="a.md" />);
  rerender(<Session path="a.md" layer={editLayer} />);
  expect(hiddenFolds(view.state)).toMatchObject([{ at: 0 }]);
  expect(useDocuments.getState().find(noteKey("a.md"))).toMatchObject({ state: "Clean", editSeq: 0 });
});

test("a requested place at the very end opens both folds", async () => {
  const { view } = await withFoldedHeadings();
  const at = TEXT.length - 1;
  act(() => requestPlace("a.md", { at }));
  await waitFor(() => expect(scrolled).toHaveBeenCalledWith(at, { y: "start" }));
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: at, head: at });
  expect(hiddenFolds(view.state)).toEqual([]);
  expect(view.state.doc.toString()).toBe(TEXT.trimEnd());
});

test("only the latest pending place moves the cursor after the syllable ends", async () => {
  const { view } = await withFoldedHeadings();
  const event = (name: string, data: string) =>
    act(() => void view.contentDOM.dispatchEvent(new CompositionEvent(name, { bubbles: true, data })));
  event("compositionstart", "");
  act(() => requestPlace("a.md", { at: TEXT.indexOf("본문") }));
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: 2, head: 2 });
  act(() => requestPlace("a.md", { heading: "둘째" }));
  act(() =>
    view.dispatch({ changes: { from: 2, insert: "ㄱ" }, selection: { anchor: 3 }, userEvent: "input.type.compose" }),
  );
  act(() => view.dispatch({ changes: { from: 2, to: 3, insert: "가" }, userEvent: "input.type.compose" }));
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: 3, head: 3 });
  expect(scrolled).not.toHaveBeenCalled();
  event("compositionend", "가");
  const at = TEXT.indexOf("##") + 1;
  await waitFor(() => expect(scrolled).toHaveBeenCalledWith(at, { y: "start" }));
  expect(scrolled).toHaveBeenCalledTimes(1);
  expect(view.state.selection.main.toJSON()).toEqual({ anchor: at, head: at });
  expect(hiddenFolds(view.state)).toMatchObject([{ at }]);
  expect(view.state.doc.toString()).toBe(TEXT.trimEnd().replace("첫", "가첫"));
});

test("a heading that is not there is said and the note stays where it was", async () => {
  show();
  await waitFor(() => expect(useDocuments.getState().find(noteKey("a.md"))?.state).toBe("Clean"));
  act(() => requestPlace("a.md", { heading: "설치" }));
  expect(await screen.findByText("‘설치’ 제목을 찾지 못했습니다.")).toBeInTheDocument();
  expect(scrolled).not.toHaveBeenCalled();
  expect(usePlaces.getState().places).toEqual({});
});

test("the cursor of a note begins at its text, and at the end of a note just made", async () => {
  const shown = async () => {
    const content = await screen.findByRole("textbox", { name: "노트 편집기" });
    await waitFor(() => expect(content).toHaveAttribute("aria-readonly", "false"));
    return EditorView.findFromDOM(content)!;
  };
  const first = show();
  const { state } = await shown();
  expect(state.selection.main.head).toBe(2);
  expect(state.field(placed)).toBe(false);
  first.unmount();

  wire.docs.write(noteKey("new.md"), "# 새 노트\n\n");
  useNoteViews.getState().settle("new.md", true);
  const made = show("new.md");
  expect((await shown()).state.selection.main.head).toBe(8);
  made.unmount();
  // Once: when the note is opened again it is a note like any other.
  expect(takeMade("new.md")).toBe(false);
});

test("the button of a notice is for the note it was said of", async () => {
  wire.docs.write(noteKey("b.md"), "# 다른 노트\n");
  useNoteViews.setState({ modes: {} });
  const { rerender } = show();
  const content = await screen.findByRole("textbox", { name: "노트 편집기" });
  act(() => EditorView.findFromDOM(content)?.state.facet(noteHost)?.say("하지 않았습니다.", true));
  rerender(<Session path="b.md" />);
  await waitFor(() => expect(screen.getByRole("textbox", { name: "노트 편집기" })).toHaveTextContent("다른 노트"));
  act(() => screen.getByRole("button", { name: "원문으로 보기" }).click());
  expect(useNoteViews.getState().modes).toEqual({ "a.md": "source" });
});

test("a note is read with the rules of notes", async () => {
  show();
  const content = await screen.findByRole("textbox", { name: "노트 편집기" });
  const { language: support } = await noteLanguage();
  await waitFor(() => expect(EditorView.findFromDOM(content)?.state.facet(language)).toBe(support));
});
