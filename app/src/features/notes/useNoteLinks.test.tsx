import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test } from "vitest";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ToastHost, useToasts } from "../../ui";
import { watchInput } from "../../workbench/input";
import { emptyLayout, findPane, LIMITS, retarget } from "../../workbench/layout";
import { closeTargets, openTarget } from "../../workbench/open";
import { PaneContext } from "../../workbench/pane";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { noteKey, noteTarget } from "./notePaths";
import { usePlaces } from "./notePlace";
import { Preview } from "./Preview";
import { NotesSession } from "./session";
import { holdNote, NotesWire } from "./test-wire";

let wire: NotesWire;
let answers: ((value: unknown) => void)[];
const opened: unknown[][] = [];
let opens: (path: string) => void;
const onOpen = (path: string, ...rest: unknown[]) => {
  opened.push([path, ...rest]);
  opens(path);
};
const HTML =
  '<a data-wiki="b">가</a> <a data-wiki="c">나</a> <a data-wiki="#여기">이 노트</a> <a data-wiki="a#여기">자기</a> <a data-wiki="b#h">제목</a>' +
  '<sup class="footnote-reference"><a href="#1">1</a></sup>';

beforeEach(() => {
  opened.length = 0;
  opens = () => {};
  answers = [];
  wire = new NotesWire();
  wire.handlers["notes.render"] = () => ({ html: HTML, mermaid: [] });
  wire.handlers["notes.resolve"] = () => new Promise((resolve) => answers.push(resolve));
  useWorkbench.setState({ layout: emptyLayout() });
  usePlaces.setState({ places: {} });
  useToasts.setState({ items: [] });
});
afterEach(cleanup);

const key = (path: string) => targetKey(noteTarget(path));
const one = (path: string) => ({ paths: [path], ambiguous: false });

/** The preview of `a.md` in the pane that shows it. */
async function show(path = "a.md") {
  holdNote(path, "x");
  openTarget(noteTarget(path), { place: "preview" });
  const id = findPane(useWorkbench.getState().layout, key(path))?.id;
  const view = render(
    <RpcProvider client={wire.client}>
      <PaneContext.Provider value={{ id, active: true, holdsFocus: () => true }}>
        <Preview path={path} onOpenNote={onOpen} />
      </PaneContext.Provider>
      <ToastHost />
    </RpcProvider>,
  );
  await screen.findByRole("link", { name: "가" });
  return view;
}
const press = (name: string) => fireEvent.click(screen.getByRole("link", { name }));
const asked = (count: number) => waitFor(() => expect(answers).toHaveLength(count));
const answer = (at: number, value: unknown) =>
  act(async () => {
    answers[at]?.(value);
    await new Promise((done) => setTimeout(done, 10));
  });

test("an answer after the pane went to another note opens nothing", async () => {
  await show();
  press("가");
  await asked(1);
  act(() => void openTarget(noteTarget("other.md"), { place: "preview" }));
  expect(findPane(useWorkbench.getState().layout, key("a.md"))).toBeUndefined();
  await answer(0, one("b.md"));
  expect(opened).toEqual([]);
});

test.each(["reader", "split popout", "split pane"])(
  "ignore a link resolved after a move away and back (%s)",
  async (kind) => {
    if (kind === "split pane") openTarget(noteTarget("a.md"));
    const id = findPane(useWorkbench.getState().layout, key("a.md"))?.id;
    if (kind === "split pane") expect(id).toBeDefined();
    const preview = (path: string) => (
      <RpcProvider client={wire.client}>
        <PaneContext.Provider value={{ id, active: true, holdsFocus: () => true }}>
          <Preview key={kind === "reader" ? "reader" : path} path={path} onOpenNote={onOpen} />
        </PaneContext.Provider>
      </RpcProvider>
    );
    holdNote("a.md", "x");
    const view = render(preview("a.md"));
    await screen.findByRole("link", { name: "가" });
    press("가");
    await asked(1);
    let from = "a.md";
    for (const path of ["sub/a.md", "a.md"]) {
      act(() => {
        if (id !== undefined) changeLayout((layout) => retarget(layout, key(from), noteTarget(path)));
        holdNote(path, "x");
        view.rerender(preview(path));
      });
      if (id !== undefined) expect(findPane(useWorkbench.getState().layout, key(path))?.id).toBe(id);
      await screen.findByRole("link", { name: "나" });
      from = path;
    }
    await answer(0, one("b.md"));
    expect(opened).toEqual([]);
    press("나");
    await asked(2);
    await answer(1, one("c.md"));
    expect(opened).toEqual([["c.md"]]);
  },
);

test("a closed popout preview cannot navigate even when the file remains open", async () => {
  holdNote("a.md", "x");
  const view = render(
    <RpcProvider client={wire.client}>
      <Preview key="a.md" path="a.md" onOpenNote={onOpen} />
    </RpcProvider>,
  );
  await screen.findByRole("link", { name: "가" });
  press("가");
  await asked(1);
  view.rerender(<RpcProvider client={wire.client}>{null}</RpcProvider>);
  await answer(0, one("b.md"));
  expect(opened).toEqual([]);
});

test("a cancelled window close reuses the key but not the old preview's link request", async () => {
  const source = noteKey("a.md");
  useDocuments.setState({ docs: {} });
  wire.docs.write(source, "x");
  render(
    <RpcProvider client={wire.client}>
      <NotesSession journal={memoryJournal()} windowId="other" />
      <Preview key="a.md" path="a.md" onOpenNote={onOpen} />
    </RpcProvider>,
  );
  const docs = useDocuments.getState;
  act(() => {
    docs().open(source, { kind: "note" });
  });
  await screen.findByRole("link", { name: "가" });
  const before = docs().find(source)!;
  press("가");
  await asked(1);
  const owner = Symbol();
  await act(async () => {
    expect(await docs().prepareWindowClose(undefined, owner)).toBe(true);
  });
  expect(docs().find(source)).toBeUndefined();
  act(() => docs().cancelWindowClose(owner));
  await screen.findByRole("link", { name: "나" });
  const restored = docs().find(source)!;
  expect(restored.key).toBe(before.key);
  expect(restored.id).not.toBe(before.id);
  await answer(0, one("b.md"));
  expect(opened).toEqual([]);
  press("나");
  await asked(2);
  await answer(1, one("c.md"));
  expect(opened).toEqual([["c.md"]]);
});

test("after the user went to another tab the note opens behind", async () => {
  const view = await show();
  const stop = watchInput(window);
  press("가");
  await asked(1);
  act(() => void openTarget(noteTarget("other.md")));
  view.rerender(<RpcProvider client={wire.client}>{null}</RpcProvider>);
  // The user types in the note they went to.
  const field = document.body.appendChild(document.createElement("textarea"));
  fireEvent.input(field);
  field.remove();
  stop();
  await answer(0, one("b.md"));
  expect(opened).toEqual([["b.md", "behind"]]);
});

test("of two presses answered in reverse only the later opens", async () => {
  await show();
  press("가");
  press("나");
  await asked(2);
  await answer(1, one("c.md"));
  await answer(0, one("b.md"));
  expect(opened).toEqual([["c.md"]]);
});

test("several candidates ask; cancelling opens nothing, choosing opens that one", async () => {
  wire.tree = [{ path: "y/b.md", title: "둘째 b", dir: false }];
  await show();
  press("가");
  await asked(1);
  await answer(0, { paths: ["x/b.md", "y/b.md"], ambiguous: true });
  const dialog = await screen.findByRole("dialog", { name: "어느 노트를 열까요?" });
  expect(opened).toEqual([]);
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(opened).toEqual([]);

  press("가");
  await asked(2);
  await answer(1, { paths: ["x/b.md", "y/b.md"], ambiguous: true });
  const again = await screen.findByRole("dialog", { name: "어느 노트를 열까요?" });
  expect(await within(again).findByRole("button", { name: "b x" })).toBeInTheDocument();
  fireEvent.click(await within(again).findByRole("button", { name: "둘째 b y" }));
  expect(opened).toEqual([["y/b.md"]]);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("nothing found and a failed look both say so", async () => {
  await show();
  press("가");
  await asked(1);
  await answer(0, { paths: [], ambiguous: false });
  expect(screen.getByText("링크가 가리키는 노트를 찾지 못했습니다.")).toBeInTheDocument();
  wire.handlers["notes.resolve"] = () => {
    throw new RpcError("notes.disabled");
  };
  press("가");
  expect(await screen.findByText(/노트 설정을 읽지 못해/)).toBeInTheDocument();
  expect(opened).toEqual([]);
});

test("a heading of this note asks the daemon nothing and leaves the place", async () => {
  await show();
  press("이 노트");
  await waitFor(() => expect(usePlaces.getState().places["a.md"]).toEqual({ heading: "여기" }));
  expect(answers).toHaveLength(0);
  expect(opened).toEqual([]);
});

test("a footnote number asks nothing and says nothing", async () => {
  await show();
  press("1");
  expect(answers).toHaveLength(0);
  expect(useToasts.getState().items).toEqual([]);
  expect(usePlaces.getState().places).toEqual({});
});

/** The user types in another note while the daemon is still answering. */
function typeElsewhere() {
  act(() => void openTarget(noteTarget("other.md")));
  const field = document.body.appendChild(document.createElement("textarea"));
  fireEvent.input(field);
  field.remove();
}

test("a refused opening leaves no waiting place", async () => {
  await show();
  act(() => {
    openTarget(noteTarget("a.md"));
    for (let n = 1; n < LIMITS.tabs; n += 1) openTarget({ kind: "empty", id: `e${n}` });
    // Back on the note: an empty pane on screen would take the next one.
    openTarget(noteTarget("a.md"), { fill: false });
  });
  opens = (path) => void openTarget(noteTarget(path), { place: "preview" });
  press("제목");
  await asked(1);
  await answer(0, one("b.md"));
  expect(findPane(useWorkbench.getState().layout, key("b.md"))).toBeUndefined();
  expect(usePlaces.getState().places).toEqual({});
});

test("a note opened behind and closed unseen drops its place", async () => {
  await show();
  opens = (path) => void openTarget(noteTarget(path), { show: "behind" });
  const stop = watchInput(window);
  press("제목");
  await asked(1);
  typeElsewhere();
  stop();
  await answer(0, one("b.md"));
  expect(usePlaces.getState().places).toEqual({ "b.md": { heading: "h" } });
  await act(async () => void (await closeTargets([key("b.md")])));
  expect(usePlaces.getState().places).toEqual({});
});

test("a heading of this note is skipped after the user moved on", async () => {
  await show();
  const stop = watchInput(window);
  press("자기");
  await asked(1);
  typeElsewhere();
  stop();
  await answer(0, one("a.md"));
  expect(usePlaces.getState().places).toEqual({});
});
