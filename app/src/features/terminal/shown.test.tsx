import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useRef } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useLayout } from "../../shell/layout";
import { useNativeRuntime } from "../../shell/nativeRuntime";
import { TooltipProvider } from "../../ui";
import { closeTargets, openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { BottomTerminal, forgetBottomPress } from "./BottomTerminal";
import { forgetShellPlaces } from "./shown";
import { openShell, ShellScreen, shell, shellKey } from "./test-shells";
import type { Session } from "./useSessions";

/** Every mount of a screen: that is when the real one attaches, and its unmount closes. */
let attaches = 0;
vi.mock("./TerminalView", () => ({
  TerminalView: (props: { id: string; focusRequest?: number; mayFocus?: () => boolean }) => {
    const area = useRef<HTMLTextAreaElement>(null);
    const asked = useRef(props.mayFocus);
    asked.current = props.mayFocus;
    useEffect(() => {
      attaches += 1;
    }, []);
    useEffect(() => {
      if (props.focusRequest !== undefined && (asked.current?.() ?? true)) area.current?.focus();
    }, [props.focusRequest]);
    return <textarea ref={area} aria-label={`셸 ${props.id}`} />;
  },
}));

const session = (id: string, projectId: string | null = null): Session => ({
  id,
  projectId,
  title: id,
  cwd: "/fixture",
  command: "bash",
  kind: "shell",
  alive: true,
  createdMs: 1,
});

let cache: QueryClient;
function CacheProbe() {
  cache = useQueryClient();
  return null;
}
function Panel() {
  const open = useLayout((state) => state.bottomOpen);
  const tab = useLayout((state) => state.bottomTab);
  return <div data-testid="bottom">{open && tab === "terminal" && <BottomTerminal />}</div>;
}

beforeEach(() => {
  resetWorkbench();
  forgetShellPlaces();
  forgetBottomPress();
  localStorage.clear();
  localStorage.setItem("devbox.bottomTerminal.none", "s1");
  useCurrentProject.getState().set(undefined);
  useNativeRuntime.setState({ bottomFocus: 0 });
  useLayout.setState({ bottomOpen: true, bottomTab: "terminal", restoreBottom: false, bottomAutoCollapsed: false });
  attaches = 0;
});

const items = [session("s1"), session("s2")];
async function mount() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <CacheProbe />
      <TooltipProvider>
        <ShellScreen />
        <Panel />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(0));
  await listed(wire);
  return wire;
}
const listed = (wire: ProjectWire) => act(async () => wire.reply("terminal.list", { rev: "1", items }));
/** A panel that appears reads the list again before it prepares its shell, or joins a read under way. */
async function appeared(wire: ProjectWire, change: () => unknown) {
  await act(async () => void change());
  await act(() => new Promise((resolve) => setTimeout(resolve, 20)));
  await listed(wire);
}

const bottom = () => within(screen.getByTestId("bottom"));
const views = () => screen.queryAllByRole("textbox", { name: "셸 s1" });
const inBottom = () => screen.getByTestId("bottom").contains(views()[0]!);
const press = () => userEvent.click(screen.getByRole("button", { name: "여기서 보기" }));
const open = (id = "s1") => act(() => openShell(id));
const shortcut = () =>
  act(() => {
    useLayout.setState({ bottomOpen: true, bottomTab: "terminal", restoreBottom: false, bottomAutoCollapsed: false });
    useNativeRuntime.setState((state) => ({ bottomFocus: state.bottomFocus + 1 }));
  });

test("a shell opened from the list leaves the bottom panel, and only a press moves it again", async () => {
  await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  expect(inBottom()).toBe(true);
  await userEvent.click(screen.getByRole("button", { name: /^실행 중s1/ }));
  expect(views()).toHaveLength(1);
  expect(inBottom()).toBe(false);
  expect(attaches).toBe(2);
  expect(bottom().getByText("본문 칸에서 보고 있습니다")).toBeVisible();
  expect(bottom().getByText("한 셸은 한 곳에서만 입력을 받습니다.")).toBeVisible();
  for (let turn = 1; turn <= 5; turn++) {
    await press();
    expect(views()).toHaveLength(1);
    expect(inBottom()).toBe(turn % 2 === 1);
    // The place the user pressed in gets the keyboard.
    expect(views()[0]).toHaveFocus();
    expect(attaches).toBe(2 + turn);
    if (turn % 2 === 1) expect(screen.getByText("하단 터미널에서 보고 있습니다")).toBeVisible();
  }
});

test.each([0, 1])("the bottom panel attaches again without the keyboard (press count %i)", async (count) => {
  useNativeRuntime.setState({ bottomFocus: count });
  await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  for (const leave of [() => open("s2"), () => act(() => void closeTargets([shellKey("s1")]))]) {
    await open();
    await act(async () => (document.activeElement as HTMLElement).blur());
    await leave();
    expect(views()).toHaveLength(1);
    expect(inBottom()).toBe(true);
    expect(views()[0]).not.toHaveFocus();
  }
});

test("the shortcut that opens a closed panel gives its shell the keyboard", async () => {
  useLayout.setState({ bottomOpen: false });
  const wire = await mount();
  await appeared(wire, shortcut);
  await waitFor(() => expect(views()).toHaveLength(1));
  expect(inBottom()).toBe(true);
  expect(views()[0]).toHaveFocus();
});

test("the shortcut takes the shell the pane shows, once", async () => {
  await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await shortcut();
  expect(views()).toHaveLength(1);
  expect(inBottom()).toBe(true);
  expect(views()[0]).toHaveFocus();
  await act(async () => (document.activeElement as HTMLElement).blur());
  await act(() => void closeTargets([shellKey("s1")]));
  expect(inBottom()).toBe(true);
  expect(views()[0]).not.toHaveFocus();
});

test("a restored bottom panel does not take the shell of a pane", async () => {
  useLayout.setState({ restoreBottom: true });
  openShell("s1");
  await mount();
  await waitFor(() => expect(bottom().getByText("본문 칸에서 보고 있습니다")).toBeVisible());
  expect(views()).toHaveLength(1);
  expect(inBottom()).toBe(false);
  expect(attaches).toBe(1);
});

const listRow = () => userEvent.click(screen.getByRole("button", { name: /^실행 중s1/ }));

test("a pane that gave its shell away does not take it back with its tab, only when opened again", async () => {
  await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await press();
  expect(inBottom()).toBe(true);
  await open("s2");
  await open("s1");
  expect(inBottom()).toBe(true);
  expect(screen.getByText("하단 터미널에서 보고 있습니다")).toBeVisible();
  await listRow();
  expect(views()).toHaveLength(1);
  expect(inBottom()).toBe(false);
  expect(views()[0]).toHaveFocus();
});

test("opening a shell whose pane is hidden takes it from a panel opened since", async () => {
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await open("s2");
  act(() => useLayout.getState().toggleBottom());
  await appeared(wire, () => useLayout.getState().toggleBottom());
  await waitFor(() => expect(inBottom()).toBe(true));
  await listRow();
  expect(views()).toHaveLength(1);
  expect(inBottom()).toBe(false);
});

test("a target that waits behind a popup takes no shell", async () => {
  await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await press();
  await open("s2");
  act(() => void openTarget(shell("s1"), { show: "behind" }));
  await open("s1");
  expect(inBottom()).toBe(true);
});

/** Fails the read under way or the next one, and answers that one afterwards. */
async function failList(wire: ProjectWire) {
  const before = wire.requests("terminal.list").length;
  act(() => void cache.invalidateQueries({ queryKey: ["terminal.list"] }));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(before));
  await act(async () => wire.fail("terminal.list"));
  expect(await bottom().findByRole("alert")).toBeVisible();
}
const recover = async (wire: ProjectWire) => {
  await appeared(wire, () => void cache.invalidateQueries({ queryKey: ["terminal.list"] }));
  await waitFor(() => expect(bottom().queryByRole("alert")).not.toBeInTheDocument());
};

test("a panel whose list failed holds no place, and takes nothing back when it recovers", async () => {
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await press();
  expect(inBottom()).toBe(true);
  await failList(wire);
  // The pane shows the shell again instead of pointing at a panel that does not.
  expect(views()).toHaveLength(1);
  expect(inBottom()).toBe(false);
  await recover(wire);
  expect(inBottom()).toBe(false);
  expect(bottom().getByText("본문 칸에서 보고 있습니다")).toBeVisible();
});

test("a press while the list is in error does nothing later", async () => {
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await failList(wire);
  await act(async () => (document.activeElement as HTMLElement).blur());
  await shortcut();
  await recover(wire);
  expect(inBottom()).toBe(false);
  expect(views()[0]).not.toHaveFocus();
});

test("a press on an ended bottom shell does not act on the next one", async () => {
  localStorage.setItem("devbox.bottomTerminal.project:p", "s2");
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  // The next list no longer has the shell of the panel.
  const before = wire.requests("terminal.list").length;
  act(() => void cache.invalidateQueries({ queryKey: ["terminal.list"] }));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(before));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("s2")] }));
  expect(await bottom().findByText("하단 터미널이 끝났습니다")).toBeVisible();
  await shortcut();
  await appeared(wire, () => useCurrentProject.getState().set("p"));
  const next = await screen.findByRole("textbox", { name: "셸 s2" });
  expect(next).not.toHaveFocus();
});

test("a change of scope does not take the shell of a pane", async () => {
  localStorage.setItem("devbox.bottomTerminal.project:p", "s2");
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open("s2");
  const pane = () => screen.getByRole("textbox", { name: "셸 s2" });
  expect(screen.getByTestId("bottom")).not.toContainElement(pane());
  await appeared(wire, () => useCurrentProject.getState().set("p"));
  await waitFor(() => expect(bottom().getByText("본문 칸에서 보고 있습니다")).toBeVisible());
  expect(screen.getByTestId("bottom")).not.toContainElement(pane());
});

test("a change of scope and back moves no shell, though the panel had taken it", async () => {
  localStorage.setItem("devbox.bottomTerminal.project:p", "s2");
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await press();
  expect(inBottom()).toBe(true);
  await appeared(wire, () => useCurrentProject.getState().set("p"));
  await waitFor(() => expect(inBottom()).toBe(false));
  await appeared(wire, () => useCurrentProject.getState().set(undefined));
  await waitFor(() => expect(bottom().getByText("본문 칸에서 보고 있습니다")).toBeVisible());
  expect(views()).toHaveLength(1);
  expect(inBottom()).toBe(false);
});

test("a change of scope while the panel shows the logs takes no shell either", async () => {
  localStorage.setItem("devbox.bottomTerminal.project:p", "s2");
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  // As the bottom tab of the logs does: the terminal of the panel is not drawn, the panel stays open.
  act(() => useLayout.getState().setBottomTab("logs"));
  await open("s2");
  await act(async () => useCurrentProject.getState().set("p"));
  await appeared(wire, () => useLayout.getState().setBottomTab("terminal"));
  await waitFor(() => expect(bottom().getByText("본문 칸에서 보고 있습니다")).toBeVisible());
});

test("a closed panel that is opened again takes the shell, as the place opened last", async () => {
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  act(() => useLayout.getState().toggleBottom());
  await appeared(wire, () => useLayout.getState().toggleBottom());
  await waitFor(() => expect(inBottom()).toBe(true));
  expect(views()).toHaveLength(1);
});
