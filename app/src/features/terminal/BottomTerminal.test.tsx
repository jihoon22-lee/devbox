import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";
import { beforeEach, expect, test, vi } from "vitest";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useLayout } from "../../shell/layout";
import { watchInput } from "../../workbench/input";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { BottomTerminal, forgetBottomPress } from "./BottomTerminal";
import type { Session } from "./useSessions";

vi.mock("./TerminalView", async () => {
  const { useEffect, useRef } = await import("react");
  return {
    // Takes the keyboard as the real view does: at a request, and only while it may.
    TerminalView: ({ id, focusRequest, mayFocus }: { id: string; focusRequest?: number; mayFocus?(): boolean }) => {
      const view = useRef<HTMLParagraphElement>(null);
      const may = useRef(mayFocus);
      may.current = mayFocus;
      useEffect(() => {
        if (focusRequest !== undefined && (may.current?.() ?? true)) view.current?.focus();
      }, [focusRequest]);
      return (
        <p ref={view} tabIndex={-1} data-focus-request={focusRequest}>
          terminal {id}
        </p>
      );
    },
  };
});
const session = (id: string, projectId: string | null = null): Session => ({
  id,
  projectId,
  title: "하단",
  cwd: "/fixture",
  command: "bash",
  kind: "shell",
  alive: true,
  createdMs: 1,
});
beforeEach(() => {
  localStorage.clear();
  useCurrentProject.getState().set(undefined);
  useLayout.setState({ bottomOpen: false, bottomTab: "terminal", restoreBottom: false });
});
let cache: QueryClient;
function CacheProbe() {
  cache = useQueryClient();
  return null;
}
function mount() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <StrictMode>
        <CacheProbe />
        <BottomTerminal />
      </StrictMode>
    </RpcProvider>,
  );
  return wire;
}
test.each(["missing", "ended"])("a restored bottom panel never creates a replacement for %s", async (kind) => {
  localStorage.setItem("devbox.layout", JSON.stringify({ version: 0, state: { bottomOpen: true } }));
  await useLayout.persist.rehydrate();
  if (kind !== "missing") localStorage.setItem("devbox.bottomTerminal.none", "old");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  const items = kind === "missing" ? [] : [{ ...session("old"), alive: false }];
  await act(async () => wire.reply("terminal.list", { rev: "1", items }));
  const open = await screen.findByRole("button", { name: "새 하단 터미널 열기" });
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(screen.queryByText("terminal old")).not.toBeInTheDocument();
  await userEvent.click(open);
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  expect(wire.request("terminal.create").params).toMatchObject({ command: null, attachZellij: null });
});
test("a restored bottom panel reconnects its remembered live session", async () => {
  localStorage.setItem("devbox.layout", JSON.stringify({ version: 0, state: { bottomOpen: true } }));
  await useLayout.persist.rehydrate();
  localStorage.setItem("devbox.bottomTerminal.none", "kept");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  expect(screen.queryByText("terminal kept")).not.toBeInTheDocument();
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("kept")] }));
  expect(await screen.findByText("terminal kept")).toBeVisible();
  expect(wire.requests("terminal.create")).toHaveLength(0);
});
test("a restored bottom panel reconnects its remembered shell after it was linked to another project", async () => {
  localStorage.setItem("devbox.layout", JSON.stringify({ version: 0, state: { bottomOpen: true } }));
  await useLayout.persist.rehydrate();
  localStorage.setItem("devbox.bottomTerminal.none", "moved");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  expect(wire.request("terminal.list").params).toEqual({ projectId: null });
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("moved", "p")] }));
  expect(await screen.findByText("terminal moved")).toBeVisible();
  expect(wire.requests("terminal.create")).toHaveLength(0);
});
test("a project switch waits for a fresh list before it creates or ends a bottom shell", async () => {
  localStorage.setItem("devbox.bottomTerminal.none", "free");
  localStorage.setItem("devbox.bottomTerminal.project:p", "newer");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("free")] }));
  expect(await screen.findByText("terminal free")).toBeVisible();
  // The cached list does not know the remembered shell of p yet.
  await act(async () => useCurrentProject.getState().set("p"));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(1));
  expect(wire.requests("terminal.create")).toHaveLength(0);
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("free"), session("newer", "p")] }));
  expect(await screen.findByText("terminal newer")).toBeVisible();
  expect(wire.requests("terminal.create")).toHaveLength(0);
});
test("StrictMode creates once, retains a just-created ID through list refresh, and remembers per project", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [] }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  await act(async () => wire.reply("terminal.create", session("bottom")));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("bottom")] }));
  expect(await screen.findByText("terminal bottom")).toBeVisible();
  expect(wire.requests("terminal.create")).toHaveLength(1);
  expect(screen.getByText("terminal bottom")).toBeVisible();
  const beforeSwitch = wire.requests("terminal.list").length;
  await act(async () => useCurrentProject.getState().set("p"));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(beforeSwitch));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("bottom")] }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(2));
  expect(wire.request("terminal.create", 1).params).toMatchObject({ projectId: "p", title: "하단" });
  await act(async () => useCurrentProject.getState().set(undefined));
  const beforeRefresh = wire.requests("terminal.list").length;
  await act(async () => wire.reply("terminal.create", session("project-bottom", "p")));
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(beforeRefresh));
  await act(async () =>
    wire.reply("terminal.list", { rev: "3", items: [session("bottom"), session("project-bottom", "p")] }),
  );
  expect(localStorage.getItem("devbox.bottomTerminal.project:p")).toBe("project-bottom");
  expect(screen.queryByText("terminal project-bottom")).not.toBeInTheDocument();
});

test("a confirmed session disappears in a newer list without automatically replacing it", async () => {
  localStorage.setItem("devbox.bottomTerminal.none", "existing");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("existing")] }));
  expect(await screen.findByText("terminal existing")).toBeVisible();
  // Reconnect refreshes queries without ending terminal sessions by itself.
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [] }));
  expect(await screen.findByRole("alert")).toHaveTextContent("하단 터미널이 끝났습니다");
  expect(wire.requests("terminal.create")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
});
test("failed automatic creation has no hot loop and retries only after the explicit button", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [] }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  await act(async () => wire.fail("terminal.create"));
  expect(await screen.findByRole("alert")).toHaveTextContent("만들지 못했습니다");
  expect(wire.requests("terminal.create")).toHaveLength(1);
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(2));
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  await act(async () => wire.reply("terminal.create", session("retry")));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("retry")] }));
  expect(await screen.findByText("terminal retry")).toBeVisible();
});

test("failed post-create refresh retries the list and reuses the confirmed created session", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [] }));
  await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
  await act(async () => wire.reply("terminal.create", session("confirmed")));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
  await act(async () => wire.fail("terminal.list"));
  expect(await screen.findByRole("alert")).toHaveTextContent("목록을 불러오지 못했습니다");
  await waitFor(() => expect(localStorage.getItem("devbox.bottomTerminal.none")).toBe("confirmed"));
  expect(wire.requests("terminal.create")).toHaveLength(1);
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(3));
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("confirmed")] }));
  expect(await screen.findByText("terminal confirmed")).toBeVisible();
  expect(wire.requests("terminal.create")).toHaveLength(1);
});

test("global focus reaches the retained bottom terminal without creating another session", async () => {
  const { useNativeRuntime } = await import("../../shell/nativeRuntime");
  useNativeRuntime.setState({ bottomFocus: 0 });
  localStorage.setItem("devbox.bottomTerminal.none", "kept");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("kept")] }));
  const terminal = await screen.findByText("terminal kept");
  act(() => useNativeRuntime.setState({ bottomFocus: 7 }));
  expect(terminal).toHaveAttribute("data-focus-request", "7");
  expect(wire.requests("terminal.create")).toHaveLength(0);
});

test.each(["pane", "sidebar", "stay"])("the shortcut's late bottom shell respects a later choice: %s", async (to) => {
  const moved = to !== "stay";
  const { useNativeRuntime } = await import("../../shell/nativeRuntime");
  forgetBottomPress();
  useNativeRuntime.setState({ bottomFocus: 0 });
  const unwatch = watchInput(window);
  const pane = document.body.appendChild(document.createElement("div"));
  if (to === "pane") pane.setAttribute("data-pane-target", "terminal:other");
  const field = pane.appendChild(document.createElement("textarea"));
  try {
    const wire = mount();
    await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
    act(() => useNativeRuntime.setState({ bottomFocus: 3 }));
    await act(async () => wire.reply("terminal.list", { rev: "1", items: [] }));
    await waitFor(() => expect(wire.requests("terminal.create")).toHaveLength(1));
    if (moved) await userEvent.click(field);
    await act(async () => wire.reply("terminal.create", session("late")));
    await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(2));
    await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("late")] }));
    const terminal = await screen.findByText("terminal late");
    expect(moved ? field : terminal).toHaveFocus();
  } finally {
    unwatch();
    pane.remove();
  }
});

test("a live bottom shell is attached again from everything, unlinked and a project alike", async () => {
  localStorage.setItem("devbox.bottomTerminal.none", "free");
  localStorage.setItem("devbox.bottomTerminal.project:p", "mine");
  const wire = mount();
  const items = [session("free"), session("mine", "p")];
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items }));
  expect(await screen.findByText("terminal free")).toBeVisible();
  for (const [change, shown] of [
    [() => useCurrentProject.getState().set("p"), "terminal mine"],
    [() => useCurrentProject.getState().showUnlinked(), "terminal free"],
    [() => useCurrentProject.getState().set("p"), "terminal mine"],
    [() => useCurrentProject.getState().set(undefined), "terminal free"],
  ] as const) {
    const before = wire.requests("terminal.list").length;
    await act(async () => change());
    await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(before));
    await act(async () => wire.reply("terminal.list", { rev: "1", items }));
    expect(await screen.findByText(shown)).toBeVisible();
  }
  expect(wire.requests("terminal.create")).toHaveLength(0);
});

test("a restored panel says there is no shell only after a list fetched since it appeared", async () => {
  localStorage.setItem("devbox.bottomTerminal.none", "free");
  localStorage.setItem("devbox.bottomTerminal.project:p", "newer");
  const wire = mount();
  await waitFor(() => expect(wire.requests("terminal.list")).toHaveLength(1));
  await act(async () => wire.reply("terminal.list", { rev: "1", items: [session("free")] }));
  expect(await screen.findByText("terminal free")).toBeVisible();
  await act(async () => {
    useLayout.setState({ restoreBottom: true });
    useCurrentProject.getState().set("p");
  });
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(1));
  const missing = () => screen.queryByText("다시 연결할 하단 터미널이 없습니다");
  expect(missing()).not.toBeInTheDocument();
  await act(async () => wire.reply("terminal.list", { rev: "2", items: [session("free")] }));
  await waitFor(() => expect(missing()).toBeInTheDocument());
  // A later poll in flight must not take the message away.
  const before = wire.requests("terminal.list").length;
  act(() => {
    void cache.invalidateQueries({ queryKey: ["terminal.list"] });
  });
  await waitFor(() => expect(wire.requests("terminal.list").length).toBeGreaterThan(before));
  expect(missing()).toBeInTheDocument();
  expect(wire.requests("terminal.create")).toHaveLength(0);
});
