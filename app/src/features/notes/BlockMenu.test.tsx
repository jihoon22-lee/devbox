import { ensureSyntaxTree } from "@codemirror/language";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, TooltipProvider, useToasts } from "../../ui";
import { languageSlot } from "../documents/editorExtensions";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { askBlockMenu, askInsert } from "./blockRequests";
import { refusalText } from "./blocks/plan";
import { NoteView } from "./NoteView";
import { noteKey } from "./notePaths";
import { useNoteViews } from "./noteViews";
import { NotesSession } from "./session";
import { NotesWire } from "./test-wire";
// The first block menu needs the editor, even on a cold test worker.
import "./NoteBody";

Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

beforeEach(() => {
  localStorage.clear();
  useNoteViews.setState({ modes: {}, last: "edit", failed: {} });
  useToasts.setState({ items: [] });
});
afterEach(cleanup);

const editor = () => screen.getByRole("textbox", { name: "노트 편집기", hidden: true });
const menu = () => screen.queryByRole("menu", { name: "블록 메뉴" });
const said = () => useToasts.getState().items.map(({ title }) => title);

/** A note in the edit view with its cursor at `¦`. */
async function show(marked: string, wire = new NotesWire()) {
  wire.docs.write(noteKey("a.md"), marked.replace("¦", ""));
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId="main" />
        <NoteView path="a.md" onOpen={() => {}} />
        <ToastHost />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(editor()).toHaveTextContent(marked.replace("¦", "").split("\n").at(-1) ?? ""));
  const view = EditorView.findFromDOM(editor()) as EditorView;
  await waitFor(() => expect(ensureSyntaxTree(view.state, view.state.doc.length, 5000)).not.toBeNull());
  act(() => {
    view.dispatch({ selection: { anchor: marked.indexOf("¦") } });
    view.focus();
  });
  return { view, wire, user: userEvent.setup() };
}
/** The browser's own menu, as the menu key brings it up. Whether it is let through. */
const browserMenu = (button = 0) => fireEvent.contextMenu(document.activeElement ?? document.body, { button });

test.each([
  ["the menu key", "{ContextMenu>}", "{/ContextMenu}"],
  ["Shift+F10", "{Shift>}{F10>}", "{/F10}{/Shift}"],
])(
  "%s opens the menu of the block with the cursor, and what is typed then goes into the moved block",
  async (_, down, up) => {
    const { view, user } = await show("하나\n\n둘¦\n\n셋");
    await user.keyboard(down);
    await waitFor(() => expect(menu()).toBeInTheDocument());
    expect(browserMenu()).toBe(false);
    await user.keyboard(up);
    await waitFor(() => expect(screen.getByRole("menuitem", { name: "유형 바꾸기" })).toHaveFocus());
    await user.keyboard("{ArrowDown}{Enter}");
    await waitFor(() => expect(menu()).toBeNull());
    await waitFor(() => expect(editor()).toHaveFocus());
    expect(view.state.doc.toString()).toBe("둘\n\n하나\n\n셋");
    expect(view.state.selection.main.head).toBe(1);
    // The right button, and the key after its release, bring up the browser's menu as before.
    await act(() => new Promise((done) => setTimeout(done, 5)));
    expect(browserMenu(2)).toBe(true);
    expect(browserMenu()).toBe(true);
  },
);

test("closed with Esc it has changed nothing, and the editor has the focus", async () => {
  const { view, user } = await show("하나¦\n\n둘");
  const { doc } = view.state;
  await user.keyboard("{ContextMenu}");
  await waitFor(() => expect(menu()).toBeInTheDocument());
  await user.keyboard("{Escape}");
  await waitFor(() => expect(editor()).toHaveFocus());
  expect(menu()).toBeNull();
  expect(view.state.doc).toBe(doc);
});

test("until the key is released its menu stays away also when there is no block menu to open", async () => {
  const { view, user } = await show("---\na: 1\n---\n¦하나\n\n둘");
  act(() => view.dispatch({ selection: { anchor: 5 } }));
  await user.keyboard("{ContextMenu>}");
  expect(said()).toEqual([refusalText.front]);
  expect(browserMenu()).toBe(false);
  expect(browserMenu(2)).toBe(true);
  // On Windows it comes right behind the release.
  fireEvent.keyUp(editor(), { key: "ContextMenu" });
  expect(browserMenu()).toBe(false);
  await act(() => new Promise((done) => setTimeout(done, 5)));
  expect(browserMenu()).toBe(true);
  act(() => view.dispatch({ selection: { anchor: 10, head: view.state.doc.length } }));
  await user.keyboard("{ContextMenu}");
  expect(said()).toEqual([refusalText.many]);
  expect(menu()).toBeNull();
});

test("on a blank line and in a note that is only read the key brings up the browser's menu", async () => {
  const { view, user, wire } = await show("하나\n¦\n둘");
  await user.keyboard("{ContextMenu>}");
  expect(browserMenu()).toBe(true);
  await user.keyboard("{/ContextMenu}");
  act(() => view.dispatch({ selection: { anchor: 1 } }));
  const leaseId = useDocuments.getState().find(noteKey("a.md"))?.leaseId ?? "";
  await wire.docs.call("documents.take", { key: noteKey("a.md"), windowId: "other" });
  act(() => wire.emit("documents.lease_lost", { key: noteKey("a.md"), leaseId }));
  await waitFor(() => expect(editor()).toHaveAttribute("aria-readonly", "true"));
  await user.keyboard("{ContextMenu>}");
  expect(browserMenu()).toBe(true);
  expect(menu()).toBeNull();
  act(() => askBlockMenu("a.md"));
  act(() => askInsert("a.md"));
  expect(menu()).toBeNull();
  expect(screen.queryByRole("combobox", { name: "넣을 블록 찾기" })).toBeNull();
  expect(said()).toEqual([]);
});

test("a block request before the Markdown language arrives is refused and never replayed", async () => {
  const { view } = await show("하나¦");
  const parser = languageSlot.get(view.state)!;
  act(() => view.dispatch({ effects: languageSlot.reconfigure([]) }));
  act(() => askBlockMenu("a.md"));
  expect(said()).toEqual([expect.stringMatching(/편집기.*다시/)]);
  act(() => view.dispatch({ effects: languageSlot.reconfigure(parser) }));
  expect(menu()).toBeNull();
  expect(editor()).toHaveFocus();
  act(() => askBlockMenu("a.md"));
  await waitFor(() => expect(menu()).toBeInTheDocument());
});

test("the palette opens it for the note it asks, and says when the cursor is in no block", async () => {
  const { view, user } = await show("하나¦\n\n둘");
  act(() => askBlockMenu("b.md"));
  expect(menu()).toBeNull();
  act(() => askBlockMenu("a.md"));
  await waitFor(() => expect(menu()).toBeInTheDocument());
  await user.keyboard("{Escape}");
  await waitFor(() => expect(editor()).toHaveFocus());
  act(() => view.dispatch({ selection: { anchor: 3 } }));
  act(() => askBlockMenu("a.md"));
  expect(menu()).toBeNull();
  expect(said()).toEqual(["빈 줄에는 블록이 없습니다. 커서를 블록에 두고 다시 여세요."]);
});
