import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect, useRef } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useLayout } from "../../shell/layout";
import { useNativeRuntime } from "../../shell/nativeRuntime";
import { TooltipProvider } from "../../ui";
import { closeTargets } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { BottomTerminal, forgetBottomPress } from "./BottomTerminal";
import { forgetShellPlaces } from "./shown";
import { openShell, ShellScreen, shellKey } from "./test-shells";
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
  return <div data-testid="bottom">{open && <BottomTerminal />}</div>;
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

test("a pane that gave its shell away does not take it back with its tab", async () => {
  await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await press();
  await press();
  expect(inBottom()).toBe(false);
  await press();
  await open("s2");
  await open("s1");
  expect(inBottom()).toBe(true);
  expect(screen.getByText("하단 터미널에서 보고 있습니다")).toBeVisible();
});

test("the bottom panel does not take a shell back after its list failed", async () => {
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  await press();
  expect(inBottom()).toBe(true);
  act(() => void cache.invalidateQueries({ queryKey: ["terminal.list"] }));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(1));
  await act(async () => wire.fail("terminal.list"));
  expect(await bottom().findByRole("alert")).toBeVisible();
  // The pane says where the shell is; it does not attach by itself while the panel reads its list again.
  expect(views()).toHaveLength(0);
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

test("a closed panel that is opened again takes the shell, as the place opened last", async () => {
  const wire = await mount();
  await waitFor(() => expect(views()).toHaveLength(1));
  await open();
  act(() => useLayout.getState().toggleBottom());
  await appeared(wire, () => useLayout.getState().toggleBottom());
  await waitFor(() => expect(inBottom()).toBe(true));
  expect(views()).toHaveLength(1);
});
