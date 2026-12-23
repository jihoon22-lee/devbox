import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { CommandPalette } from "../shell/CommandPalette";
import { useCommands } from "../shell/commands";
import { Dialog } from "../ui";
import { startedHere, watchInput } from "./input";
import type { PaneKinds } from "./kinds";
import { closePane } from "./layout";
import { openTarget } from "./open";
import { usePane } from "./pane";
import { resetWorkbench, useWorkbench } from "./store";
import { change, fakeKinds, renderArea, run, section } from "./test-kinds";

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  ready.clear();
  useCommands.setState({ items: new Map() });
});

const open = (...args: Parameters<typeof openTarget>) => act(() => void openTarget(...args));
const tick = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 20)));

/** A screen that is ready only when the test says so, and then moves into itself if it still may. */
const ready = new Map<string, () => void>();
function Late({ id }: { id: string }) {
  const pane = usePane();
  const [on, set] = useState(false);
  ready.set(id, () => set(true));
  // biome-ignore lint/correctness/useExhaustiveDependencies: like a shell, only readiness and a new request count.
  useEffect(() => {
    if (on && pane.holdsFocus()) document.getElementById(`late-${id}`)?.focus();
  }, [on, pane.focusRequest]);
  return <input id={`late-${id}`} aria-label={`${id} 늦은 입력`} />;
}
const kinds: PaneKinds = {
  ...fakeKinds,
  container: { icon: <i />, ownsFocus: true, render: (target) => <Late id={target.id} /> },
};
const box = (id: string) => screen.getByRole("textbox", { name: `${id} 늦은 입력` });

test("a screen that owns the focus takes it when ready, unless the user went elsewhere", () => {
  renderArea(kinds);
  open({ kind: "container", id: "a" });
  expect(section("container:a")).toHaveFocus();
  act(() => ready.get("a")!());
  expect(box("a")).toHaveFocus();

  open(run("B"));
  open({ kind: "container", id: "c" }, { place: "right" });
  act(() => section("run:B")!.focus());
  act(() => ready.get("c")!());
  expect(section("run:B")).toHaveFocus();
});

test("a screen that is ready late does not pull the focus from another field of its pane", () => {
  function Both() {
    return (
      <>
        <input aria-label="지시" />
        <Late id="a" />
      </>
    );
  }
  renderArea({ container: { icon: <i />, ownsFocus: true, render: () => <Both /> } });
  open({ kind: "container", id: "a" });
  const field = screen.getByRole("textbox", { name: "지시" });
  act(() => field.focus());
  act(() => ready.get("a")!());
  expect(field).toHaveFocus();
});

test("Enter on a pane goes inside", async () => {
  const user = userEvent.setup();
  renderArea(kinds);
  open(run("A"));
  await user.keyboard("{Enter}");
  expect(screen.getByRole("textbox", { name: "A 입력" })).toHaveFocus();
  open({ kind: "container", id: "a" });
  act(() => ready.get("a")!());
  act(() => section("container:a")!.focus());
  await user.keyboard("{Enter}");
  expect(box("a")).toHaveFocus();
});

test("a pane opened from the palette keeps the focus after the palette is gone", async () => {
  const user = userEvent.setup();
  const command = () => void openTarget(run("B"), { place: "right" });
  useCommands.getState().register({ id: "open", label: "열기 명령", run: command });
  let show = () => {};
  function Palette() {
    const [on, set] = useState(false);
    show = () => set(true);
    return <CommandPalette open={on} onOpenChange={set} />;
  }
  renderArea();
  render(<Palette />);
  open(run("A"));
  // Opened by its key: the palette remembers the pane's field as where it came from.
  const previous = screen.getByRole("textbox", { name: "A 입력" });
  act(() => previous.focus());
  act(() => show());
  await user.keyboard("{Enter}");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await tick();
  expect(previous).toBeInTheDocument();
  expect(section("run:B")).toHaveFocus();
});

test("with a dialog left open only the tab shows and the dialog keeps the focus", async () => {
  renderArea();
  render(
    <Dialog open onOpenChange={() => {}} title="새 작업">
      <input aria-label="지시" />
    </Dialog>,
  );
  const field = screen.getByRole("textbox", { name: "지시" });
  act(() => field.focus());
  open(run("A"));
  await tick();
  expect(section("run:A")).not.toBeNull();
  expect(field).toHaveFocus();
  // The request is dropped, not kept for when the dialog is gone.
  expect(useWorkbench.getState().focus).toBeUndefined();
});

test("nothing takes the focus while Korean is being composed", async () => {
  const stop = watchInput(window);
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  const field = screen.getByRole("textbox", { name: "A 입력" });
  await user.click(field);
  act(() => void field.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true })));
  open(run("B"), { place: "right" });
  expect(field).toHaveFocus();
  act(() => void field.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })));
  stop();
});

test("a result that comes late does not count as here once the user moved or typed", async () => {
  const stop = watchInput(window);
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  let here = startedHere();
  expect(here()).toBe(true);
  act(() => section("run:A")!.focus());
  expect(here()).toBe(false);
  act(() => section("run:B")!.focus());
  expect(here()).toBe(false);
  here = startedHere();
  expect(here()).toBe(true);
  await user.type(screen.getByRole("textbox", { name: "B 입력" }), "x");
  expect(here()).toBe(false);
  stop();
});

test("closing the pane that had the focus passes it to the new active pane", async () => {
  const user = userEvent.setup();
  renderArea(kinds);
  open(run("A"));
  open({ kind: "container", id: "c" }, { place: "right" });
  act(() => ready.get("c")!());
  expect(box("c")).toHaveFocus();
  await user.click(screen.getByRole("button", { name: "컨테이너 칸 닫기" }));
  expect(section("run:A")).toHaveFocus();
});

test("a pane that vanishes by itself passes the focus to the pane, not into its screen", () => {
  renderArea(kinds);
  open({ kind: "container", id: "a" });
  open(run("B"), { place: "right" });
  act(() => screen.getByRole("textbox", { name: "B 입력" }).focus());
  change((l) => closePane(l, "run:B"));
  expect(section("container:a")).toHaveFocus();
  act(() => ready.get("a")!());
  expect(section("container:a")).toHaveFocus();
});

test("an old request does not come back when its tab is shown again by itself", () => {
  renderArea(kinds);
  open({ kind: "container", id: "a" });
  open(run("B"), { show: "visible" });
  act(() => screen.getByRole("textbox", { name: "B 입력" }).focus());
  change((l) => closePane(l, "run:B"));
  expect(section("container:a")).toHaveFocus();
  act(() => ready.get("a")!());
  expect(section("container:a")).toHaveFocus();
});

test("at the start the active pane takes the focus from the document body", () => {
  openTarget(run("A"), { show: "behind" });
  renderArea();
  expect(section("run:A")).toHaveFocus();
});

test("showing without focusing leaves the focus where it was", () => {
  renderArea();
  open(run("A"));
  act(() => screen.getByRole("textbox", { name: "A 입력" }).focus());
  open(run("B"), { place: "right", show: "visible" });
  expect(screen.getByRole("textbox", { name: "A 입력" })).toHaveFocus();
  open(run("C"), { show: "behind" });
  expect(section("run:C")).toBeNull();
  expect(useWorkbench.getState().layout.tabs).toHaveLength(2);
});

test("closing another pane with the mouse leaves the current pane and the focus", async () => {
  const user = userEvent.setup();
  renderArea();
  open(run("A"));
  open(run("B"), { place: "right" });
  open(run("C"), { place: "down" });
  const field = screen.getByRole("textbox", { name: "A 입력" });
  await user.click(field);
  const closes = screen.getAllByRole("button", { name: "실행 칸 닫기" });
  await user.click(closes.find((button) => section("run:B")!.contains(button))!);
  expect(section("run:B")).toBeNull();
  expect(field).toHaveFocus();
  expect(section("run:A")).toHaveAttribute("aria-current", "true");
});

test("a dialog of a pane's screen does not make that pane current", () => {
  const outside = () => createPortal(<input aria-label="창 입력" />, document.body);
  renderArea({ ...fakeKinds, container: { icon: <i />, render: outside } });
  open({ kind: "container", id: "c" });
  open(run("A"), { place: "right" });
  act(() => screen.getByRole("textbox", { name: "창 입력" }).focus());
  expect(section("run:A")).toHaveAttribute("aria-current", "true");
  expect(useWorkbench.getState().focus?.key).toBe("run:A");
});
