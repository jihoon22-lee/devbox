import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useRpcQuery } from "../../rpc/query";
import { RpcProvider } from "../../rpc/RpcProvider";
import { TooltipProvider } from "../../ui";
import { AttentionBridge } from "../notifications/AttentionBridge";
import { useNotifications } from "../notifications/store";
import { ProjectDataProvider } from "../projects/ProjectData";
import { ProjectWire, projects } from "../projects/test-wire";
import { AgentDataProvider } from "./AgentData";
import { PlaceSelect } from "./AgentFilterBar";
import { AgentGrid } from "./AgentGrid";
import { AgentList } from "./AgentList";
import { AgentDetail } from "./detail/AgentDetail";
import { useAgentsData } from "./hooks";
import { type AgentTask, ownerProject, taskPlace } from "./model";
import { task } from "./test-fixtures";
import { useAgentsUi } from "./ui";

vi.mock("../terminal/TerminalView", () => ({ TerminalView: () => <div /> }));
beforeEach(() => {
  useAgentsUi.getState().resetFilter();
  useAgentsUi.setState({ detailTabs: {} });
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
});
afterEach(() => {
  cleanup();
  useNotifications.getState().clear();
  vi.unstubAllGlobals();
});

const folder: AgentTask = {
  ...task("w", "waiting"),
  projectId: null,
  baseBranch: null,
  branch: null,
  worktreePath: null,
  location: "managed",
  workdir: "/home/tester/devbox-work/x",
  attention: { kind: "input", message: "approve", atMs: 1 },
};

test("only a project's own folder and work folders have its rights", () => {
  for (const location of ["project", "worktree"] as const) expect(ownerProject({ location, projectId: "a" })).toBe("a");
  for (const location of ["managed", "directory"] as const)
    expect(ownerProject({ location, projectId: "a" })).toBeUndefined();
});

test("a task's place is its project's name, and a folder task's folder without one", () => {
  const home = "/home/tester";
  expect(taskPlace(folder, projects, home)).toBe("~/devbox-work/x");
  expect(taskPlace({ ...folder, projectId: "a" }, projects, home)).toBe("devbox");
  expect(taskPlace({ ...folder, projectId: "gone" }, projects, home)).toBe("~/devbox-work/x");
  expect(taskPlace({ ...task("a"), projectId: "gone" }, projects, home)).toBe("프로젝트를 찾을 수 없음");
});

test("a project list that has not arrived cannot declare a task's project missing", async () => {
  const wire = new ProjectWire();
  const change = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <PlaceSelect value="project:a" onChange={change} />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  const selected = screen.getByRole("combobox", { name: "위치 필터" });
  expect(selected).toHaveDisplayValue("프로젝트 이름 확인 전");
  expect(taskPlace({ ...task("a"), projectId: "a" }, undefined)).toBe("프로젝트 이름 확인 전");
  expect(taskPlace(folder, undefined, "/home/tester")).toBe("~/devbox-work/x");
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await waitFor(() => expect(selected).toHaveDisplayValue("devbox"));
  expect(change).not.toHaveBeenCalled();
});

function Screens() {
  const data = useAgentsData();
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  return (
    <>
      <section aria-label="목록">
        <AgentList data={data} header={null} />
      </section>
      <AgentGrid tasks={data.tasks} home={home} onOpen={() => {}} />
      <AgentDetail id="w" data={data} />
    </>
  );
}

test.each([
  { name: "without a project", projectId: null },
  { name: "linked to a project that is gone", projectId: "gone" },
])("a folder task $name shows its folder and reads nothing of a project", async ({ projectId }) => {
  const wire = new ProjectWire({ trustNotRequired: true });
  const item = { ...folder, projectId };
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <ProjectDataProvider>
          <AgentDataProvider>
            <AttentionBridge />
            <Screens />
          </AgentDataProvider>
        </ProjectDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("system.info")).not.toHaveLength(0));
  await act(async () => wire.reply("system.info", { homeDir: "/home/tester" }));
  await waitFor(() => expect(wire.requests("projects.list")).not.toHaveLength(0));
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  await act(async () => wire.reply("agents.list", { rev: "1", items: [item] }));
  await waitFor(() => expect(wire.requests("agents.get")).not.toHaveLength(0));
  await act(async () => wire.reply("agents.get", item));

  const list = screen.getByRole("region", { name: "목록" });
  const grid = screen.getByRole("region", { name: "에이전트 터미널 격자" });
  const detail = screen.getByRole("article", { name: "에이전트 작업 상세" });
  for (const view of [list, grid, detail])
    expect(within(view).getByTitle(item.workdir)).toHaveTextContent("~/devbox-work/x");
  await waitFor(() => expect(useNotifications.getState().items[0]?.body).toBe("~/devbox-work/x · claude — approve"));

  await userEvent.click(within(detail).getByRole("button", { name: /^더 보기/ }));
  expect(screen.getByRole("menuitem", { name: "검토 시작" })).toBeInTheDocument();
  for (const name of ["테스트 실행", "폐기"]) expect(screen.queryByRole("menuitem", { name })).toBeNull();
  expect(screen.getByRole("menuitem", { name: "세션 끝내기" })).toBeInTheDocument();
  await userEvent.keyboard("{Escape}");
  expect(screen.queryByText("테스트 설정 필요")).toBeNull();
  expect(within(detail).queryByRole("button", { name: "기준 반영" })).toBeNull();

  // Its changes come from the folder view, and it has no test runs.
  expect(within(detail).queryByRole("tab", { name: "실행" })).toBeNull();
  await userEvent.click(within(detail).getByRole("tab", { name: "변경" }));
  await waitFor(() => expect(wire.requests("folders.open")).toHaveLength(1));
  expect(wire.request("folders.open").params).toEqual({ task: "w" });
  for (const method of ["agents.changes", "runtime.runs", "projects.config", "git.overview"])
    expect(wire.requests(method)).toHaveLength(0);
});

test("a notice caught up before the home folder is known waits to shorten the folder", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).not.toHaveLength(0));
  await act(async () => wire.reply("agents.list", { rev: "1", items: [folder] }));
  expect(useNotifications.getState().items).toHaveLength(0);
  await act(async () => wire.reply("system.info", { homeDir: "/home/tester" }));
  await waitFor(() => expect(useNotifications.getState().items[0]?.body).toBe("~/devbox-work/x · claude — approve"));
});
