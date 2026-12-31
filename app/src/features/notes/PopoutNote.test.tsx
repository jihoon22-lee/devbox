import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { buildRouter } from "../../shell/router";
import { ToastHost, TooltipProvider } from "../../ui";
import { emptyLayout } from "../../workbench/layout";
import { useWorkbench } from "../../workbench/store";
import { memoryJournal } from "../documents/offlineJournal";
import { usePlaces } from "./notePlace";
import { PopoutNote } from "./PopoutNote";
import { NotesSession } from "./session";
import { NotesWire } from "./test-wire";
// Prepare the real editor before timing the popout link and its late reply.
import "./NoteBody";

// jsdom has no layout: what CodeMirror asks of a range.
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});

let wire: NotesWire;
let answers: ((value: unknown) => void)[];
beforeEach(() => {
  answers = [];
  wire = new NotesWire();
  wire.docs.write({ root: "vault", path: "a.md" }, "a body");
  wire.docs.write({ root: "vault", path: "b.md" }, "b body");
  wire.handlers["system.info"] = () => ({ notesVault: "/owned/vault" });
  wire.handlers["notes.render"] = () => ({ html: '<a data-wiki="b#h">가</a>', mermaid: [] });
  wire.handlers["notes.resolve"] = () => new Promise((resolve) => answers.push(resolve));
  useWorkbench.setState({ layout: emptyLayout() });
  usePlaces.setState({ places: {} });
});
afterEach(cleanup);

/** The popout of `a.md` with its preview, after its link was pressed. */
async function pressed(asks = 1) {
  const router = buildRouter(
    { frame: () => null, pages: {}, popouts: [{ path: "/popout/note/$key", component: PopoutNote }] },
    createMemoryHistory({ initialEntries: ["/popout/note/a.md"] }),
  );
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId="popout-note-61" />
        <RouterProvider router={router} />
        <ToastHost />
      </RpcProvider>
    </TooltipProvider>,
  );
  const editor = await screen.findByRole("textbox", { name: "노트 편집기" });
  await waitFor(() => expect(editor).toHaveTextContent("a body"));
  fireEvent.click(screen.getByRole("button", { name: "미리보기 분할" }));
  fireEvent.click(await screen.findByRole("link", { name: "가" }));
  await waitFor(() => expect(answers).toHaveLength(asks));
  return { router, editor };
}
const answer = (value: unknown) =>
  act(async () => {
    answers[0]?.(value);
    await new Promise((done) => setTimeout(done, 20));
  });

test("without input the late answer moves the window", async () => {
  const { router } = await pressed();
  await answer({ paths: ["b.md"], ambiguous: false });
  await waitFor(() => expect(router.state.location.pathname).toContain("b.md"));
});

test("after typing, the window stays on the note and no place waits", async () => {
  const { router, editor } = await pressed();
  fireEvent.keyDown(editor, { key: "x" });
  await answer({ paths: ["b.md"], ambiguous: false });
  expect(router.state.location.pathname).toContain("a.md");
  expect(usePlaces.getState().places).toEqual({});
});

test("after typing, no dialog comes up over it", async () => {
  const { editor } = await pressed();
  fireEvent.keyDown(editor, { key: "x" });
  await answer({ paths: ["x/b.md", "y/b.md"], ambiguous: true });
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a devbox: link only says where it can be opened, and asks nothing", async () => {
  wire.handlers["notes.render"] = () => ({ html: '<a href="devbox:run/r1">가</a>', mermaid: [] });
  const { router } = await pressed(0);
  expect(await screen.findByText("주 창에서 열 수 있습니다.")).toBeInTheDocument();
  expect(wire.requests("runtime.get")).toEqual([]);
  expect(router.state.location.pathname).toBe("/popout/note/a.md");
});
