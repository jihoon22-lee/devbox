import { EditorView } from "@codemirror/view";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, type MockInstance, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, useToasts } from "../../ui";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { useOpenDocument } from "../documents/useOpenDocument";
import { NoteEditor } from "./NoteEditor";
import { noteKey } from "./notePaths";
import { requestPlace, usePlaces } from "./notePlace";
import { NotesSession } from "./session";
import { NotesWire } from "./test-wire";

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

const TEXT = "# 첫째\n\n본문\n\n## 둘째\n\n끝\n";
let wire: NotesWire;
let scrolled: MockInstance<typeof EditorView.scrollIntoView>;

function Open() {
  useOpenDocument(noteKey("a.md"), { kind: "note" });
  return <NoteEditor path="a.md" candidates={[]} />;
}
beforeEach(() => {
  wire = new NotesWire();
  wire.docs.write(noteKey("a.md"), TEXT);
  usePlaces.setState({ places: {} });
  useToasts.setState({ items: [] });
  scrolled = vi.spyOn(EditorView, "scrollIntoView");
});
afterEach(cleanup);

const show = () =>
  render(
    <RpcProvider client={wire.client}>
      <NotesSession journal={memoryJournal()} windowId="main" />
      <Open />
      <ToastHost />
    </RpcProvider>,
  );

test("a place asked before the note shows is gone to when its text is there, and only once", async () => {
  requestPlace("a.md", { heading: "둘째" });
  show();
  await waitFor(() => expect(scrolled).toHaveBeenCalledWith(TEXT.indexOf("## 둘째"), { y: "start" }));
  expect(usePlaces.getState().places).toEqual({});
  expect(scrolled).toHaveBeenCalledTimes(1);
  expect(useToasts.getState().items).toEqual([]);
});

test("a heading that is not there is said and the note stays where it was", async () => {
  show();
  await waitFor(() => expect(useDocuments.getState().find(noteKey("a.md"))?.state).toBe("Clean"));
  act(() => requestPlace("a.md", { heading: "설치" }));
  expect(await screen.findByText("‘설치’ 제목을 찾지 못했습니다.")).toBeInTheDocument();
  expect(scrolled).not.toHaveBeenCalled();
  expect(usePlaces.getState().places).toEqual({});
});
