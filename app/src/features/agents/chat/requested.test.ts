import { act, fireEvent, renderHook } from "@testing-library/react";
import { watchInput } from "../../../workbench/input";
import { closeTargets, openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useNotifications } from "../../notifications/store";
import { askForRequest, requestHandled, useDueRequest, useRequested } from "./requested";

const notice = (id: string, request?: number) =>
  useNotifications
    .getState()
    .push({ key: `agent:${id}`, id, kind: "agent", title: "같은 제목", body: "승인", request });
const requested = (task: string) => renderHook(() => useRequested(task)).result;

beforeEach(() => {
  resetWorkbench();
  useNotifications.getState().clear();
  for (const id of ["a", "b"]) openTarget({ kind: "agent", id });
});

test("a notice is asked for by its task, and each time anew", () => {
  notice("a", 3);
  notice("b", 0);
  const [a, b] = [requested("a"), requested("b")];
  act(() => askForRequest("a"));
  expect(a.current?.position).toBe(3);
  expect(b.current).toBeUndefined();
  const first = a.current!;
  act(() => askForRequest("a"));
  expect(a.current?.position).toBe(3);
  expect(a.current?.version).not.toBe(first.version);
  // What was asked for meanwhile is still to be done.
  act(() => requestHandled("a", first.version));
  expect(a.current).toBeDefined();
  act(() => requestHandled("a", a.current!.version));
  expect(a.current).toBeUndefined();
  act(() => askForRequest("b"));
  expect(b.current?.position).toBe(0);
  act(() => requestHandled("b", b.current!.version));
});

test("a notice without a request, or of a task that got no tab, asks for nothing", () => {
  notice("a");
  notice("elsewhere", 4);
  const [a, gone, elsewhere] = [requested("a"), requested("gone"), requested("elsewhere")];
  act(() => {
    askForRequest("a");
    askForRequest("gone");
    askForRequest("elsewhere");
  });
  expect([a.current, gone.current, elsewhere.current]).toEqual([undefined, undefined, undefined]);
});

test("a later notice of the task without a request takes back what was asked for", () => {
  notice("a", 3);
  const a = requested("a");
  act(() => askForRequest("a"));
  notice("a");
  act(() => askForRequest("a"));
  expect(a.current).toBeUndefined();
});

/** The screen of a task: its list with a row, and its composer. */
function drawn(task: string) {
  const pane = document.body.appendChild(document.createElement("section"));
  pane.dataset.paneTarget = `agent:${task}`;
  pane.innerHTML = '<div role="log"><article></article></div><textarea></textarea>';
  return { row: pane.querySelector("article")!, composer: pane.querySelector("textarea")! };
}
const put = (tag: string, role: string) => {
  const element = document.body.appendChild(document.createElement(tag));
  element.setAttribute("role", role);
  return element;
};

describe("what was asked for", () => {
  let stop: () => void;
  beforeEach(() => {
    stop = watchInput(window);
    notice("a", 3);
    notice("b", 5);
  });
  afterEach(() => {
    stop();
    document.body.replaceChildren();
  });

  test.each(["dialog", "menu"])("waits behind a %s", async (role) => {
    const due = renderHook(() => useDueRequest("a")).result;
    const front = put("div", role);
    act(() => askForRequest("a"));
    expect(due.current).toBeUndefined();
    // The composer knows of it: it is not to take the focus.
    expect(requested("a").current?.position).toBe(3);
    front.remove();
    await vi.waitFor(() => expect(due.current?.position).toBe(3));
  });

  test("waits for the end of a composition, whose last word is no going on", async () => {
    const due = renderHook(() => useDueRequest("a")).result;
    const { composer } = drawn("a");
    fireEvent.compositionStart(composer);
    act(() => askForRequest("a"));
    expect(due.current).toBeUndefined();
    act(() => void fireEvent.input(composer, { target: { value: "가" } }));
    fireEvent.compositionEnd(composer);
    await vi.waitFor(() => expect(due.current?.position).toBe(3));
  });

  test("goes with its tab", async () => {
    act(() => {
      askForRequest("a");
      askForRequest("b");
    });
    await act(() => closeTargets(["agent:a"]));
    act(() => void openTarget({ kind: "agent", id: "a" }));
    expect(requested("a").current).toBeUndefined();
    expect(requested("b").current?.position).toBe(5);
  });

  type Drawn = ReturnType<typeof drawn>;
  test.each<[string, (of: Drawn) => void]>([
    ["the wheel", ({ row }) => fireEvent.wheel(row, { deltaY: -100 })],
    ["a press in the list", ({ row }) => fireEvent.pointerDown(row)],
    ["a key that scrolls", ({ row }) => fireEvent.keyDown(row, { key: "PageUp" })],
    ["a word", ({ composer }) => fireEvent.input(composer, { target: { value: "x" } })],
    ["a composition", ({ composer }) => fireEvent.compositionStart(composer)],
  ])("goes when its reader goes on with %s", (_name, act_) => {
    const [a, b] = [requested("a"), requested("b")];
    act(() => {
      askForRequest("a");
      askForRequest("b");
    });
    act(() => act_(drawn("a")));
    expect(a.current).toBeUndefined();
    expect(b.current?.position).toBe(5);
  });

  test("stays while its reader only moves about", () => {
    const a = requested("a");
    const { row, composer } = drawn("a");
    act(() => askForRequest("a"));
    act(() => {
      composer.focus();
      fireEvent.pointerDown(composer);
      fireEvent.keyDown(composer, { key: "ArrowUp" });
      fireEvent.keyDown(row, { key: "Control", ctrlKey: true });
      fireEvent.wheel(row, { deltaY: 1, ctrlKey: true });
      fireEvent.input(put("input", "textbox"), { target: { value: "elsewhere" } });
    });
    expect(a.current?.position).toBe(3);
  });
});
