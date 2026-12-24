import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { AgentDataProvider } from "./AgentData";
import { AgentList } from "./AgentList";
import { useAgentsData } from "./hooks";
import { chatTask, profiles, task } from "./test-fixtures";
import { useAgentsUi } from "./ui";

beforeEach(() => {
  useAgentsUi.getState().resetFilter();
  useCurrentProject.setState({ id: undefined, unlinked: false });
});
function List() {
  return <AgentList data={useAgentsData()} header={null} />;
}
async function setup(items: typeof projects, tasks: ReturnType<typeof task>[] = []) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <AgentDataProvider>
          <List />
        </AgentDataProvider>
      </ProjectDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items });
    wire.reply("agents.list", { rev: "1", items: tasks });
    wire.reply("agents.profiles", { items: profiles });
  });
  return wire;
}

test("[끊긴 작업 재개] does not count a conversation", async () => {
  await setup(projects, [
    { ...task("l1", "failed"), reason: "session_lost", sessionId: "s1" },
    { ...chatTask("c", "failed"), reason: "session_lost" },
  ]);
  expect(await screen.findByRole("button", { name: "끊긴 작업 재개 (1)" })).toBeInTheDocument();
});
// The list's own header holds [새 에이전트 작업] (AgentsRoute.test.tsx).
test.each([
  ["no project is registered", []],
  ["projects exist", projects],
])("the empty list keeps its title and leaves the action to the body: %s", async (_, items) => {
  await setup(items);
  expect(await screen.findByText("에이전트 작업이 없습니다")).toBeInTheDocument();
  expect(screen.getByText("새 에이전트 작업으로 도구와 지시문을 선택하세요.")).toBeInTheDocument();
  expect(screen.queryByRole("button")).toBeNull();
});

test("filter bar narrows tasks and resets when no task matches", async () => {
  useCurrentProject.setState({ id: "a" });
  await setup(projects, [
    { ...task("t1", "running"), projectId: "a", profile: "claude" },
    { ...task("t2", "review"), projectId: "b", profile: "codex" },
  ]);
  expect(await screen.findByText("작업 t1")).toBeInTheDocument();
  expect(screen.getByText("작업 t2")).toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "현재 범위만" }));
  expect(screen.getByText("작업 t1")).toBeInTheDocument();
  expect(screen.queryByText("작업 t2")).toBeNull();
  await userEvent.selectOptions(screen.getByLabelText("도구 필터"), "codex");
  expect(screen.getByText("조건에 맞는 에이전트 작업이 없습니다")).toBeInTheDocument();
  await userEvent.click(screen.getAllByRole("button", { name: "필터 초기화" })[0]!);
  expect(screen.getByText("작업 t2")).toBeInTheDocument();
});

test("failed group offers sequential bulk resume for session_lost tasks with partial failure notice", async () => {
  const wire = await setup(projects, [
    { ...task("l1", "failed"), reason: "session_lost", sessionId: "s1" },
    { ...task("l2", "failed"), reason: "session_lost", sessionId: "s2" },
    { ...task("other", "failed"), reason: "exit:1", sessionId: "s3" },
  ]);
  const bulk = await screen.findByRole("button", { name: "끊긴 작업 재개 (2)" });
  await userEvent.click(bulk);
  await waitFor(() => expect(wire.requests("agents.resume")).toHaveLength(1));
  expect(wire.request("agents.resume", 0).params).toEqual({ id: "l1" });
  await act(async () => wire.reply("agents.resume", task("l1", "running")));
  await waitFor(() => expect(wire.requests("agents.resume")).toHaveLength(2));
  expect(wire.request("agents.resume", 1).params).toEqual({ id: "l2" });
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.resume", 1).id,
      error: { code: "agents.session_missing" },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("끊긴 작업 2개 중 1개를 재개하지 못했습니다.");
});
