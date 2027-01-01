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
  await userEvent.selectOptions(screen.getByLabelText("위치 필터"), "지금 범위");
  expect(screen.getByText("작업 t1")).toBeInTheDocument();
  expect(screen.queryByText("작업 t2")).toBeNull();
  await userEvent.selectOptions(screen.getByLabelText("도구 필터"), "codex");
  expect(screen.getByText("조건에 맞는 에이전트 작업이 없습니다")).toBeInTheDocument();
  await userEvent.click(screen.getAllByRole("button", { name: "필터 초기화" })[0]!);
  expect(screen.getByText("작업 t2")).toBeInTheDocument();
});

test("the places are the projects, what is linked to none, and the scope while there is one", async () => {
  const places = () => [...(screen.getByLabelText("위치 필터") as HTMLSelectElement).options].map((one) => one.text);
  await setup(projects, [
    { ...task("t1"), projectId: "a" },
    { ...chatTask("t2"), projectId: null, location: "directory" as const, workdir: "/fixture/free" },
  ]);
  await screen.findByText("작업 t1");
  expect(places()).toEqual(["모든 위치", "프로젝트 연결 없음", "devbox", "family"]);
  act(() => useCurrentProject.getState().set("a"));
  expect(places()).toEqual(["모든 위치", "지금 범위", "프로젝트 연결 없음", "devbox", "family"]);
  await userEvent.selectOptions(screen.getByLabelText("위치 필터"), "프로젝트 연결 없음");
  expect(screen.queryByText("작업 t1")).toBeNull();
  expect(screen.getByText("작업 t2")).toBeInTheDocument();
  await userEvent.selectOptions(screen.getByLabelText("위치 필터"), "family");
  expect(screen.getByText("조건에 맞는 에이전트 작업이 없습니다")).toBeInTheDocument();
});

test("each row says its place and tool, and only a terminal that it is one", async () => {
  await setup(projects, [task("cli"), chatTask("chat")]);
  const line = async (title: string) =>
    (await screen.findByText(title)).closest("button")!.querySelector("[title='/fixture/worktree']");
  expect(await line("작업 cli")).toHaveTextContent(/^devbox · Claude Code 터미널$/);
  expect(await line("작업 chat")).toHaveTextContent(/^devbox · Claude Code$/);
});

test("a_removed_project_resets_the_place", async () => {
  useAgentsUi.getState().setFilter({ place: "project:b", profile: "claude" });
  const wire = await setup(projects, [{ ...task("t1"), projectId: "a" }]);
  const place = await screen.findByLabelText("위치 필터");
  expect(place).toHaveDisplayValue("family");
  expect(screen.queryByText("작업 t1")).toBeNull();
  const { id: subId } = wire.sent.find((message) => message.topic === "projects.changed")!;
  const change = async (rev: string) => {
    const before = wire.requests("projects.list").length;
    await act(async () => wire.deliver({ type: "event", subId, rev, payload: {} }));
    await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(before + 1));
  };
  await change("2");
  // Not before the list has said so: a list that is being read, or failed, tells nothing.
  expect(place).toHaveDisplayValue("family");
  await act(async () => wire.fail("projects.list"));
  expect(place).toHaveDisplayValue("family");
  await change("3");
  await act(async () => wire.reply("projects.list", { rev: "3", items: projects.slice(0, 1) }));
  await waitFor(() => expect(place).toHaveDisplayValue("모든 위치"));
  expect(useAgentsUi.getState().filter).toMatchObject({ place: "", profile: "claude" });
  expect(screen.getByText("작업 t1")).toBeInTheDocument();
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

test("the task menu defers the exact occurrence and offers reading only for results", async () => {
  const wire = await setup(projects, [task("b", "idle"), task("ask", "waiting")]);
  await waitFor(() => expect(wire.requests("agents.attention")).toHaveLength(1));
  const shared = {
    atMs: 10,
    request: null,
    requester: null,
    parentId: null,
    newsId: null,
    untilMs: null,
    unread: true,
  };
  await act(async () =>
    wire.reply("agents.attention", {
      rev: "1",
      items: [
        { ...shared, id: "b", kind: "result", mark: "only-b" },
        { ...shared, id: "ask", kind: "request", mark: "only-ask" },
      ],
    }),
  );
  await screen.findByRole("region", { name: "새 결과" });
  await userEvent.click(screen.getByRole("button", { name: "작업 ask 메뉴" }));
  expect(screen.queryByRole("menuitem", { name: "결과 읽음" })).toBeNull();
  const before = Date.now();
  await userEvent.click(await screen.findByRole("menuitem", { name: "30분 미루기" }));
  await waitFor(() => expect(wire.requests("agents.snooze")).toHaveLength(1));
  const params = wire.requests("agents.snooze")[0]!.params as { id: string; mark: string; untilMs: number };
  expect(params).toMatchObject({ id: "ask", mark: "only-ask" });
  expect(params.untilMs).toBeGreaterThanOrEqual(before + 1800000);
  expect(params.untilMs).toBeLessThanOrEqual(Date.now() + 1800000);
  await act(async () => wire.reply("agents.snooze", { rev: "2" }));
  await userEvent.click(screen.getByRole("button", { name: "작업 b 메뉴" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "결과 읽음" }));
  await waitFor(() => expect(wire.requests("agents.mark_read")[0]?.params).toEqual({ id: "b", mark: "only-b" }));
});
