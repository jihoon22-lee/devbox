import { useQueryClient } from "@tanstack/react-query";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { CommandPalette } from "../../shell/CommandPalette";
import { useCommands } from "../../shell/commands";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { AgentCommands } from "../agents/AgentCommands";
import { AgentDataProvider } from "../agents/AgentData";
import { profiles, task } from "../agents/test-fixtures";
import { ProjectDataProvider, useProjectData } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { registerSettingsNavigation, useSettingsUi } from "./open";
import { SettingsCommands } from "./SettingsCommands";

afterEach(() => {
  cleanup();
  useCurrentProject.setState({ id: undefined });
  useSettingsUi.setState({ tab: "general" });
});

test("registers open agent tasks, direct settings tabs, and current-project launch in command palette", async () => {
  useCurrentProject.setState({ id: "a" });
  const wire = new ProjectWire({ trustNotRequired: true });
  resetWorkbench();
  const navSettings = vi.fn();
  const onLaunched = vi.fn();
  const unreg = registerSettingsNavigation(navSettings);
  try {
    render(
      <RpcProvider client={wire.client}>
        <ProjectDataProvider>
          <AgentDataProvider>
            <AgentCommands />
            <SettingsCommands paletteOpen onLaunched={onLaunched} />
          </AgentDataProvider>
        </ProjectDataProvider>
      </RpcProvider>,
    );
    await waitFor(() => expect(wire.requests("projects.config")).toHaveLength(1));
    await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
    await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(1));
    await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
    await act(async () => {
      wire.reply("projects.list", { rev: "1", items: projects });
      wire.reply("agents.profiles", { items: profiles });
      wire.reply("agents.list", {
        rev: "1",
        items: [
          { ...task("open-1", "waiting"), title: "로그인 고치기", profile: "codex" },
          { ...task("closed-1", "closed"), title: "끝난 작업" },
        ],
      });
      wire.reply("projects.config", {
        config: { agent: {}, launch: { services: ["web"], terminals: [], agents: [] } },
        error: null,
      });
    });
    await waitFor(() => expect(useCommands.getState().items.get("agents.open.open-1")).toBeDefined());
    const list = useCommands.getState().items;
    const taskCmd = list.get("agents.open.open-1");
    expect(taskCmd?.label).toBe("작업으로 이동: 로그인 고치기 · Codex · 입력 대기");
    expect(list.get("agents.open.closed-1")).toBeUndefined();
    taskCmd?.run();
    expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "open-1" });

    const diagCmd = list.get("settings.tab.diagnostics");
    expect(diagCmd?.label).toBe("설정: 앱 진단");
    diagCmd?.run();
    expect(useSettingsUi.getState().tab).toBe("diagnostics");
    expect(navSettings).toHaveBeenCalledOnce();
    const performance = list.get("settings.tab.performance");
    expect(performance?.label).toBe("설정: 성능");
    performance?.run();
    expect(useSettingsUi.getState().tab).toBe("performance");
    expect(navSettings).toHaveBeenCalledTimes(2);

    const launchCmd = list.get("projects.launch");
    expect(launchCmd?.label).toBe("시작 구성 실행 · devbox");
    launchCmd?.run();
    await waitFor(() => expect(wire.requests("projects.launch")).toHaveLength(1));
    await act(async () =>
      wire.reply("projects.launch", { terminals: 0, agents: 0, services: 1, terminalIds: [], rev: "2" }),
    );
    await waitFor(() => expect(onLaunched).toHaveBeenCalledWith(expect.objectContaining({ services: 1 })));
  } finally {
    unreg();
  }
});

test("refreshing unrelated project metadata keeps the launch action stable during a press", async () => {
  useCurrentProject.setState({ id: "a" });
  const wire = new ProjectWire();
  function Favorite() {
    const project = useProjectData().data?.items.find((item) => item.id === "a");
    return project?.favorite ? "즐겨찾기" : null;
  }
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <Favorite />
        <SettingsCommands paletteOpen onLaunched={vi.fn()} />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await waitFor(() => expect(wire.requests("projects.config")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items: projects });
    wire.reply("projects.config", {
      config: { agent: {}, launch: { services: ["web"], terminals: [], agents: [] } },
      error: null,
    });
  });
  const action = () => useCommands.getState().items.get("projects.launch");
  await waitFor(() => expect(action()?.label).toBe("시작 구성 실행 · devbox"));
  const before = action();
  const subId = wire.sent.find((message) => message.topic === "projects.changed")!.id;
  await act(async () => wire.deliver({ type: "event", subId, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(2));
  await act(async () =>
    wire.reply("projects.list", {
      rev: "2",
      items: projects.map((project) => ({ ...project, favorite: true })),
    }),
  );
  expect(await screen.findByText("즐겨찾기")).toBeInTheDocument();
  expect(action()).toBe(before);
  expect(wire.requests("projects.launch")).toHaveLength(0);
});

const launchConfig = { config: { agent: {}, launch: { services: ["web"], terminals: [], agents: [] } }, error: null };
function CachedSecondConfig() {
  const cache = useQueryClient();
  useEffect(() => {
    cache.setQueryData(["projects.config", { id: "b" }], launchConfig);
  }, [cache]);
  return null;
}

test.each([
  { name: "devbox", choose: "arrow", delayed: false },
  { name: "devbox", choose: "click", delayed: false },
  { name: "family", choose: "arrow", delayed: false },
  { name: "devbox", choose: "search", delayed: true },
])("switching launch targets requires a fresh selection ($name, $choose)", async ({ name, choose, delayed }) => {
  const user = userEvent.setup();
  const wire = new ProjectWire({ trustNotRequired: true });
  const close = vi.fn();
  useCurrentProject.getState().set("a");
  render(
    <RpcProvider client={wire.client}>
      {!delayed && <CachedSecondConfig />}
      <ProjectDataProvider>
        <SettingsCommands paletteOpen onLaunched={vi.fn()} />
        <CommandPalette open onOpenChange={close} />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("projects.config")).toHaveLength(1));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", {
      rev: "1",
      items: projects.map((project) =>
        project.id === "b" ? { ...project, name, path: `/fixture/b/${name}` } : project,
      ),
    });
    wire.reply("projects.config", launchConfig);
  });
  const input = screen.getByRole("combobox");
  await user.type(input, "시작 구성");
  const first = await screen.findByRole("option", { selected: true, name: "시작 구성 실행 · devbox" });
  const launch = () => useCommands.getState().items.get("projects.launch");
  const previous = launch();
  if (choose === "click") await user.pointer({ target: first, keys: "[MouseLeft>]" });
  act(() => useCurrentProject.getState().set("b"));
  if (delayed) {
    expect(screen.queryByRole("option")).toBeNull();
    await waitFor(() => expect(wire.requests("projects.config")).toHaveLength(2));
    await act(async () => wire.reply("projects.config", launchConfig));
  }
  const next = await screen.findByRole("option", { name: `시작 구성 실행 · ${name}` });
  expect(launch()?.run).not.toBe(previous?.run);
  if (choose === "click") await user.pointer({ target: next, keys: "[/MouseLeft]" });
  await user.keyboard("{Enter}");
  const requests = () => [wire.requests("projects.trust_preview"), wire.requests("projects.launch")];
  expect(requests()).toEqual([[], []]);
  expect(close).not.toHaveBeenCalled();
  expect(input).toHaveFocus();
  expect(input).not.toHaveAttribute("aria-activedescendant");
  expect(next).toHaveAttribute("aria-selected", "false");

  if (choose === "click") await user.click(next);
  else {
    if (choose === "search") await user.type(input, " 실행");
    else await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("option", { selected: true })).toBe(next);
    await user.keyboard("{Enter}");
  }
  await waitFor(() => expect(requests()).toMatchObject([[{ params: { id: "b" } }], [{ params: { id: "b" } }]]));
  expect(close).toHaveBeenCalledExactlyOnceWith(false);
  await act(async () =>
    wire.reply("projects.launch", { terminals: 0, agents: 0, services: 1, terminalIds: [], rev: "2" }),
  );
});
