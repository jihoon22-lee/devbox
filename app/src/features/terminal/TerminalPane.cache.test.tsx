import { focusManager } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { isValidElement } from "react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import * as tooltips from "../../ui/Tooltip";
import { Area } from "../../workbench/Area";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { AgentDataProvider } from "../agents/AgentData";
import { task } from "../agents/test-fixtures";
import { ProjectDataProvider } from "../projects/ProjectData";
import { ProjectWire } from "../projects/test-wire";
import { useShellPanes } from "./shellPanes";
import { openShell } from "./test-shells";
import type { Session } from "./useSessions";

vi.mock("./TerminalView", () => ({
  TerminalView: ({ id }: { id: string }) => <div data-testid="attached">{id}</div>,
}));

// Shell keeps list polling in a sibling of the workbench.
function ShellPanes() {
  useShellPanes();
  return null;
}

beforeEach(() => {
  vi.useFakeTimers();
  resetWorkbench();
  localStorage.clear();
});
afterEach(() => {
  cleanup();
  focusManager.setFocused(undefined);
  vi.restoreAllMocks();
  vi.useRealTimers();
  resetWorkbench();
});

const advance = (ms = 5) =>
  act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
const items: Session[] = ["a", "b", "c", "t"].map((id) => ({
  id,
  title: id,
  kind: id === "t" ? "agent" : "shell",
  projectId: null,
  cwd: "/fixture",
  createdMs: 1,
  alive: true,
  command: "bash",
}));

async function setup(agent = false) {
  const tool = vi.spyOn(tooltips, "Tooltip");
  const wire = new ProjectWire();
  if (agent) openTarget({ kind: "agent", id: "task" });
  for (const id of ["a", "b", "c"]) openShell(id);
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <ShellPanes />
            <Area />
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await advance();
  const count = () => wire.requests("terminal.list").length;
  expect(count()).toBe(1);
  const reply = async (rows = items, rev = "1") => {
    wire.reply("terminal.list", { rev, items: rows });
    await advance();
  };
  if (agent) wire.reply("agents.list", { rev: "1", items: [task("task")] });
  await reply();
  expect(screen.getByTestId("attached")).toHaveTextContent("c");
  tool.mockClear();
  const updates = () =>
    tool.mock.calls.filter(
      ([{ children }]) => isValidElement<{ "data-tab-id"?: string }>(children) && children.props["data-tab-id"],
    ).length;
  const choose = async (name: string) => {
    fireEvent.click(screen.getByRole("tab", { name }));
    await advance();
  };
  return { wire, count, updates, choose, reply };
}

test("switching live shell tabs needs no list reads and renders only the two affected buttons", async () => {
  const f = await setup();
  for (const id of ["a", "b", "c"]) {
    await f.choose(id);
    expect(screen.getByTestId("attached")).toHaveTextContent(id);
  }
  expect.soft(f.count()).toBe(1);
  expect(f.updates()).toBe(6);
});

test("an agent terminal with a recent live session shares the list on return", async () => {
  const f = await setup(true);
  await f.choose("작업 task");
  expect(screen.getByTestId("attached")).toHaveTextContent("t");
  expect(f.count()).toBe(1);
  await f.choose("b");
  await f.choose("작업 task");
  expect(screen.getByTestId("attached")).toHaveTextContent("t");
  expect(f.count()).toBe(1);
});

test("a focus refresh leaves buttons alone until the labels change", async () => {
  const f = await setup();
  focusManager.setFocused(false);
  focusManager.setFocused(true);
  await advance();
  expect(f.count()).toBe(2);
  await f.reply();
  expect.soft(f.updates()).toBe(0);
  await advance(2000);
  expect(f.count()).toBe(3);
  await f.reply(
    items.map((item) => ({ ...item, title: item.id.toUpperCase() })),
    "2",
  );
  expect(screen.getByRole("tab", { name: "C" })).toHaveAttribute("aria-selected", "true");
});

test("a failed refresh is retried when returning to a recently seen shell", async () => {
  const f = await setup();
  focusManager.setFocused(false);
  focusManager.setFocused(true);
  await advance();
  f.wire.fail("terminal.list");
  await advance();
  await f.choose("a");
  expect(f.count()).toBe(3);
});

test("returning after the polling interval reads the list even before the next timer fires", async () => {
  const f = await setup();
  vi.setSystemTime(Date.now() + 2000);
  await f.choose("a");
  expect(f.count()).toBe(2);
});

test("a terminal change and a reconnect each refresh a recent list", async () => {
  const f = await setup();
  await f.choose("a");
  const subscription = f.wire.sent.find((msg) => msg.type === "subscribe" && msg.topic === "terminal.changed")!;
  f.wire.deliver({ type: "event", subId: subscription.id, rev: "2", payload: { rev: "2" } });
  await advance();
  expect(f.count()).toBe(2);
  await f.reply(
    items.filter((item) => item.id !== "c"),
    "2",
  );
  expect(screen.queryByRole("tab", { name: "c" })).toBeNull();
  act(() => f.wire.close());
  await advance();
  act(() => f.wire.connect());
  await advance();
  expect(f.count()).toBe(3);
  await f.reply(
    items.filter((item) => item.id === "b"),
    "3",
  );
  expect(screen.getByTestId("attached")).toHaveTextContent("b");
});
