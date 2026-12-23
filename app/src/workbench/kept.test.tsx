import { act, fireEvent, render, screen } from "@testing-library/react";
import { useCallback, useState } from "react";
import { useKept, useKeptRef, useKeptScroll } from "./kept";
import type { PaneKinds } from "./kinds";
import { closePane, detachPane, findPane, mergeTab } from "./layout";
import { openTarget } from "./open";
import { resetWorkbench, useWorkbench } from "./store";
import { change, renderArea, run } from "./test-kinds";

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  setters.clear();
});

const open = (...args: Parameters<typeof openTarget>) => act(() => void openTarget(...args));
const setters = new Map<string, (value: string) => void>();
function Note({ id }: { id: string }) {
  const [text, setText] = useKept("note", () => "처음");
  const times = useKeptRef("times", 0);
  const [drawn] = useState(() => ++times.current);
  setters.set(id, setText);
  return (
    <p>
      {id}:{text}:{drawn}
    </p>
  );
}
const kinds: PaneKinds = { run: { icon: <i />, render: (target) => <Note id={target.id} /> } };

test("a kept value survives hiding and moving, and is forgotten when the pane closes", () => {
  renderArea(kinds);
  open(run("A"));
  act(() => setters.get("A")!("쓴 글"));
  expect(screen.getByText("A:쓴 글:1")).toBeVisible();
  open(run("B"));
  expect(screen.queryByText(/^A:/)).toBeNull();
  // An answer that arrives while the pane is hidden.
  act(() => setters.get("A")!("늦은 답"));
  open(run("A"));
  expect(screen.getByText("A:늦은 답:2")).toBeVisible();
  change((l) => detachPane(l, "run:A"));
  change((l) => mergeTab(l, findPane(l, "run:A")!.tab.id, "run:B", "right"));
  expect(screen.getByText(/^A:늦은 답/)).toBeVisible();
  change((l) => closePane(l, "run:A"));
  open(run("A"));
  expect(screen.getByText("A:처음:1")).toBeVisible();
});

test("outside a pane it is ordinary state", () => {
  const view = render(<Note id="x" />);
  act(() => setters.get("x")!("쓴 글"));
  expect(screen.getByText("x:쓴 글:1")).toBeVisible();
  view.unmount();
  render(<Note id="x" />);
  expect(screen.getByText("x:처음:1")).toBeVisible();
});

/** jsdom has no layout: the height is what the content says, and a scroll position is remembered. */
function measure(node: HTMLElement) {
  let top = 0;
  Object.defineProperties(node, {
    clientHeight: { configurable: true, get: () => 100 },
    scrollHeight: { configurable: true, get: () => Math.max(100, node.childElementCount * 100) },
    scrollTop: { configurable: true, get: () => top, set: (value: number) => (top = value) },
  });
}
const rows = new Map<string, (count: number) => void>();
function Scroller({ id }: { id: string }) {
  const [count, set] = useKept("rows", 0);
  const [shown, show] = useState(count);
  const kept = useKeptScroll("list");
  rows.set(id, (next) => {
    set(next);
    show(next);
  });
  return (
    <div
      data-testid={`scroll-${id}`}
      ref={useCallback(
        (node: HTMLDivElement | null) => {
          if (node && !("measured" in node.dataset)) {
            node.dataset.measured = "";
            measure(node);
          }
          return kept(node);
        },
        [kept],
      )}
    >
      {Array.from({ length: shown }, (_, i) => (
        <span key={i}>{i}</span>
      ))}
    </div>
  );
}
const scrolling: PaneKinds = {
  run: { icon: <i />, render: (target) => <Scroller id={target.id} /> },
  agent: { icon: <i />, render: () => <p /> },
};
const away = () => open({ kind: "agent", id: "away" });
const list = () => screen.getByTestId("scroll-A");
const settle = () => act(async () => {});

test("the scroll position comes back once, also when the content arrives late", async () => {
  renderArea(scrolling);
  open(run("A"));
  act(() => rows.get("A")!(5));
  list().scrollTop = 250;
  fireEvent.scroll(list());
  away();
  open(run("A"));
  // Still short: the content is shown again only when it is fetched.
  act(() => rows.get("A")!(0));
  away();
  open(run("A"));
  expect(list().scrollTop).toBe(0);
  act(() => rows.get("A")!(2));
  await settle();
  expect(list().scrollTop).toBe(0);
  act(() => rows.get("A")!(5));
  await settle();
  expect(list().scrollTop).toBe(250);
  list().scrollTop = 10;
  act(() => rows.get("A")!(6));
  await settle();
  expect(list().scrollTop).toBe(10);
});

test("a scroll of the user's before the content arrived is left as it is", async () => {
  renderArea(scrolling);
  open(run("A"));
  act(() => rows.get("A")!(5));
  list().scrollTop = 250;
  fireEvent.scroll(list());
  act(() => rows.get("A")!(0));
  away();
  open(run("A"));
  act(() => rows.get("A")!(2));
  list().scrollTop = 40;
  fireEvent.scroll(list());
  act(() => rows.get("A")!(5));
  await settle();
  expect(list().scrollTop).toBe(40);
  expect(useWorkbench.getState().layout.tabs).toHaveLength(2);
});

// 500 high and 100 shown leaves 400. A browser under a scaled display can keep a little more.
test.each([400.5, 401.9])("a position at the very bottom, kept as %s of 400, comes back", (kept) => {
  renderArea(scrolling);
  open(run("A"));
  act(() => rows.get("A")!(5));
  list().scrollTop = kept;
  fireEvent.scroll(list());
  away();
  open(run("A"));
  expect(list().scrollTop).toBe(kept);
});

test("a position well past the end of the content waits until the content has grown", async () => {
  renderArea(scrolling);
  open(run("A"));
  act(() => rows.get("A")!(6));
  list().scrollTop = 405;
  fireEvent.scroll(list());
  act(() => rows.get("A")!(5));
  away();
  open(run("A"));
  expect(list().scrollTop).toBe(0);
  act(() => rows.get("A")!(6));
  await settle();
  expect(list().scrollTop).toBe(405);
});

test("an element that takes another name goes to that name's position", async () => {
  let pick = (_name: string) => {};
  let resize = (_count: number) => {};
  function Detail() {
    const [name, setName] = useState("one");
    const [count, setCount] = useState(5);
    pick = setName;
    resize = setCount;
    const kept = useKeptScroll(name);
    return (
      <div
        data-testid="detail"
        ref={useCallback(
          (node: HTMLDivElement | null) => {
            if (node && !("measured" in node.dataset)) {
              node.dataset.measured = "";
              measure(node);
            }
            return kept(node);
          },
          [kept],
        )}
      >
        {Array.from({ length: count }, (_, i) => (
          <span key={i}>{i}</span>
        ))}
      </div>
    );
  }
  renderArea({ run: { icon: <i />, render: () => <Detail /> } });
  open(run("A"));
  const node = () => screen.getByTestId("detail");
  const scroll = (top: number) => {
    node().scrollTop = top;
    fireEvent.scroll(node());
  };
  scroll(250);
  act(() => pick("two"));
  expect(node().scrollTop).toBe(0);
  scroll(100);
  act(() => pick("one"));
  expect(node().scrollTop).toBe(250);
  act(() => pick("two"));
  expect(node().scrollTop).toBe(100);

  // Still too short for the position of "one": it starts at the top and waits.
  act(() => resize(3));
  act(() => pick("one"));
  expect(node().scrollTop).toBe(0);
  // The scroll event a browser sends for that move is not the user's.
  fireEvent.scroll(node());
  act(() => resize(5));
  await settle();
  expect(node().scrollTop).toBe(250);
});
