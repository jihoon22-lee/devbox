import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { activeSource } from "../../shell/startSource";
import { TooltipProvider } from "../../ui";
import { setRatio } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { changeLayout, resetWorkbench, startWorkbench, useWorkbench } from "../../workbench/store";
import { OLD_LAYOUT } from "../../workbench/test-old";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { useNewTerminal } from "./newTerminal";
import { openLaunched, useShellPanes } from "./shellPanes";
import { openShell, openShells, ShellScreen } from "./test-shells";
import type { Session } from "./useSessions";

/** Every time a screen is mounted: that is when the real one attaches its shell. */
const attached: string[] = [];
vi.mock("./TerminalView", () => ({
  TerminalView: ({ id }: { id: string }) => {
    useEffect(() => {
      attached.push(id);
    }, [id]);
    return <div data-testid={`view-${id}`}>view {id}</div>;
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
function ShellPanesOnly() {
  useShellPanes();
  return null;
}
let cache: QueryClient;
function CacheProbe() {
  cache = useQueryClient();
  return null;
}
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.getState().set(undefined);
  attached.length = 0;
});
function mount(screens = <ShellScreen />) {
  const wire = new ProjectWire();
  const view = render(
    <RpcProvider client={wire.client}>
      <CacheProbe />
      <TooltipProvider>{screens}</TooltipProvider>
    </RpcProvider>,
  );
  return Object.assign(wire, { view });
}
async function reply(wire: ProjectWire, items: Session[], rev = "1", count = 1, nextAfterId?: string) {
  // A pane that mounts reads the list too: the reply answers the newest of at least `count` requests.
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThanOrEqual(count));
  await act(async () => wire.reply("terminal.list", { rev, items, ...(nextAfterId && { nextAfterId }) }));
}
const reread = () =>
  act(() => {
    void cache.invalidateQueries({ queryKey: ["terminal.list"] });
  });

test("a restored pane waits for a live shell in the list, whatever it is linked to", async () => {
  openShell("kept");
  openShell("foreign");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  expect(screen.queryByText("view foreign")).not.toBeInTheDocument();
  expect(screen.getByText("저장된 터미널을 확인하는 중…")).toBeVisible();
  expect(activeSource()).toBeUndefined();
  expect(wire.request("terminal.list").params).toEqual({ projectId: null });
  await reply(wire, [session("kept"), session("foreign", "p")]);
  expect(await screen.findByText("view foreign")).toBeVisible();
  expect(activeSource()).toEqual({ kind: "terminal", id: "foreign" });
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(wire.requests("terminal.close")).toHaveLength(0);
});

test("a list that was read already attaches without waiting for the next reply", async () => {
  openShell("s1");
  openShell("s2");
  const wire = mount();
  await reply(wire, [session("s1"), session("s2")]);
  expect(await screen.findByText("view s2")).toBeVisible();
  expect(attached).toEqual(["s2"]);
  await userEvent.click(screen.getByRole("tab", { name: "s1" }));
  // The new screen asks the list again, and attaches before the answer.
  expect(attached).toEqual(["s2", "s1"]);
});

test("a late or failed list removes no pane, and a list that answered without a shell does", async () => {
  openShell("kept");
  openShell("gone");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  expect(openShells()).toEqual([["kept"], ["gone"]]);
  await act(async () => wire.fail("terminal.list"));
  expect(await screen.findByText("터미널 목록을 확인하지 못했습니다")).toBeVisible();
  expect(openShells()).toEqual([["kept"], ["gone"]]);
  await userEvent.click(screen.getAllByRole("button", { name: "다시 시도" }).at(-1)!);
  await reply(wire, [session("kept"), session("gone")], "1", 2);
  expect(await screen.findByText("view gone")).toBeVisible();
  reread();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(3));
  expect(openShells()).toEqual([["kept"], ["gone"]]);
  await reply(wire, [session("kept")], "2", 3);
  await waitFor(() => expect(openShells()).toEqual([["kept"]]));
});

const drop = (wire: ProjectWire) => act(async () => wire.close());
async function back(wire: ProjectWire) {
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
}

test("a connection lost after a shell was made, before the list is read again, removes no pane", async () => {
  openShell("old");
  const wire = mount();
  await reply(wire, [session("old")]);
  expect(await screen.findByText("view old")).toBeVisible();
  // As a creation whose reply came: the pane is there, and the guard is let go when the connection goes.
  act(() => useNewTerminal.setState({ busy: true }));
  act(() => openShell("new"));
  await drop(wire);
  act(() => useNewTerminal.setState({ busy: false }));
  await act(async () => {});
  expect(openShells()).toEqual([["old"], ["new"]]);
});

test("a connection lost while the list is read removes no pane", async () => {
  openShell("old");
  const wire = mount();
  await reply(wire, [session("old")]);
  reread();
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThanOrEqual(2));
  act(() => openShell("new"));
  await drop(wire);
  await act(async () => {});
  expect(openShells()).toEqual([["old"], ["new"]]);
});

test("after a reconnect only a list read on the new connection removes panes", async () => {
  openShell("old");
  const wire = mount();
  await reply(wire, [session("old")]);
  act(() => useNewTerminal.setState({ busy: true }));
  act(() => openShell("new"));
  await drop(wire);
  act(() => useNewTerminal.setState({ busy: false }));
  const sent = wire.requests("terminal.list").length;
  await back(wire);
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(sent));
  expect(openShells()).toEqual([["old"], ["new"]]);
  // A read given up, as a creation or a rename gives one up, leaves the old list looking settled.
  await act(async () => {
    await cache.cancelQueries({ queryKey: ["terminal.list"] });
    // TanStack tells its observers on a timer.
    await new Promise((done) => setTimeout(done, 10));
  });
  expect(openShells()).toEqual([["old"], ["new"]]);
  const before = wire.requests("terminal.list").length;
  reread();
  await reply(wire, [session("new")], "2", before + 1);
  await waitFor(() => expect(openShells()).toEqual([["new"]]));
});

test("the 300th shell of the list keeps its pane", async () => {
  openShell("s300");
  const wire = mount();
  const all = Array.from({ length: 300 }, (_, index) => session(`s${index + 1}`));
  await reply(wire, all.slice(0, 256), "1", 1, "1:s256");
  expect(openShells()).toEqual([["s300"]]);
  expect(screen.queryByText("view s300")).not.toBeInTheDocument();
  await reply(wire, all.slice(256), "1", 2);
  expect(await screen.findByText("view s300")).toBeVisible();
  expect(openShells()).toEqual([["s300"]]);
});

test("a shell linked to another project leaves the list but keeps its pane", async () => {
  useCurrentProject.getState().set("a");
  openShell("s1");
  const wire = mount();
  await reply(wire, [session("s1", "a")]);
  expect(await screen.findByText("view s1")).toBeVisible();
  reread();
  await reply(wire, [session("s1", "b")], "2", 2);
  await waitFor(() => expect(document.querySelector("[data-terminal-list-session]")).toBeNull());
  expect(screen.getByText("view s1")).toBeVisible();
  expect(attached).toEqual(["s1"]);
});

test("changing the scope leaves the screen of a shell attached", async () => {
  openShell("s1");
  const wire = mount();
  await reply(wire, [session("s1")]);
  const view = await screen.findByTestId("view-s1");
  for (const change of [
    () => useCurrentProject.getState().set("a"),
    () => useCurrentProject.getState().showUnlinked(),
  ]) {
    act(change);
    expect(screen.getByTestId("view-s1")).toBe(view);
  }
  expect(attached).toEqual(["s1"]);
  expect(openShells()).toEqual([["s1"]]);
});

test("removing the project of a shell changes the list only", async () => {
  useCurrentProject.getState().set("a");
  openShell("s1");
  const wire = mount(
    <ProjectDataProvider>
      <ShellScreen />
    </ProjectDataProvider>,
  );
  await reply(wire, [session("s1", "a")]);
  const view = await screen.findByTestId("view-s1");
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: [projects[1]] }));
  await waitFor(() => expect(useCurrentProject.getState().id).toBeUndefined());
  expect(screen.getByTestId("view-s1")).toBe(view);
  expect(attached).toEqual(["s1"]);
  expect(openShells()).toEqual([["s1"]]);
});

test("a list older than a start configuration does not remove the shells it opened", async () => {
  openShell("old");
  const wire = mount();
  await reply(wire, [session("old")], "9");
  act(() => openLaunched(["web", "logs"], "10", "focus"));
  expect(openShells()).toEqual([["old"], ["web"], ["logs"]]);
  expect(useWorkbench.getState().layout.active).toBe(useWorkbench.getState().layout.tabs[2]!.id);
  const sent = () => wire.requests("terminal.list").length;
  await reply(wire, [session("old")], "9", 2);
  await waitFor(() => expect(cache.getQueryState(["terminal.list", { projectId: null }])?.fetchStatus).toBe("idle"));
  expect(openShells()).toEqual([["old"], ["web"], ["logs"]]);
  const before = sent();
  reread();
  await reply(wire, [session("old"), session("web")], "10", before + 1);
  await waitFor(() => expect(openShells()).toEqual([["old"], ["web"]]));
});

test("shells of a start configuration that come while the user is elsewhere open behind", () => {
  openShell("old");
  mount();
  const { layout, focus } = useWorkbench.getState();
  const shown = layout.active;
  act(() => openLaunched(["web", "logs"], "2", "behind"));
  expect(openShells()).toEqual([["old"], ["web"], ["logs"]]);
  expect(useWorkbench.getState().layout.active).toBe(shown);
  expect(useWorkbench.getState().focus).toBe(focus);
});

test("a layout without a shell pane reads no list for the panes", async () => {
  const wire = mount(<ShellPanesOnly />);
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("terminal.list")).toHaveLength(0);
});

test("tabs and the ratio come back after a reload and the shells attach again", async () => {
  startWorkbench();
  openShell("s1");
  openShell("s2", "right", "s1");
  openShell("s3");
  changeLayout((layout) => setRatio(layout, layout.tabs[0]!.id, [], 0.3));
  const first = mount();
  await reply(first, [session("s1"), session("s2"), session("s3")]);
  await act(async () => {});
  first.view.unmount();
  resetWorkbench();
  attached.length = 0;
  startWorkbench();
  expect(openShells()).toEqual([["s1", "s2"], ["s3"]]);
  expect(useWorkbench.getState().layout.tabs[0]!.root).toMatchObject({ ratio: 0.3 });
  const wire = mount();
  await reply(wire, [session("s1"), session("s2"), session("s3")]);
  expect(await screen.findByText("view s3")).toBeVisible();
  expect(attached).toEqual(["s3"]);
});

test.each([
  ["a chosen project", "p1", ["shared", "api"]],
  ["no chosen project", undefined, ["loose"]],
])(
  "the layout of 1.0.5 with %s gives one pane to each shell and attaches the shown ones",
  async (_, project, shown) => {
    localStorage.setItem("devbox.terminalLayout", OLD_LAYOUT);
    useCurrentProject.getState().set(project);
    startWorkbench();
    expect(openShells().flat().toSorted()).toEqual(["api", "loose", "shared", "web"]);
    const wire = mount();
    await reply(
      wire,
      ["shared", "api", "loose", "web"].map((id) => session(id)),
    );
    await waitFor(() => expect(attached.toSorted()).toEqual([...shown].toSorted()));
  },
);

test("an active folder pane of a shell keeps the shell list read, so a move is noticed", async () => {
  openTarget({ kind: "folder", session: "s1" });
  const wire = mount(<ShellPanesOnly />);
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("s1")] }));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2), { timeout: 3000 });
});
