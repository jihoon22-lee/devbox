import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { AgentDataProvider } from "./AgentData";
import { AgentList } from "./AgentList";
import { useAgentsData } from "./hooks";
import { profiles, task } from "./test-fixtures";
import { useAgentsUi } from "./ui";

beforeEach(() => {
  useAgentsUi.getState().resetFilter();
  useCurrentProject.setState({ id: undefined });
});
function List() {
  return <AgentList data={useAgentsData()} onSelect={() => {}} header={null} />;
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
// [프로젝트 추가] and [새 에이전트 작업] are the body's actions (AgentsPage.test.tsx), so they stay in view with the list collapsed.
test.each([
  ["no project is registered", [], "프로젝트를 추가한 뒤 새 에이전트 작업을 만들 수 있습니다."],
  ["projects exist", projects, "새 에이전트 작업으로 도구와 지시문을 선택하세요."],
])("the empty list keeps its title and leaves the action to the body: %s", async (_, items, body) => {
  await setup(items);
  expect(await screen.findByText("에이전트 작업이 없습니다")).toBeInTheDocument();
  expect(screen.getByText(body)).toBeInTheDocument();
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
  await userEvent.click(screen.getByRole("button", { name: "현재 프로젝트만" }));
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
