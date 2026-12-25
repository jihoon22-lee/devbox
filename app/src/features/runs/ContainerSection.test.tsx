import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ContainerInfo } from "../../rpc/gen/rpc";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { ContainerSection, containerView } from "./ContainerSection";
import { RunsRoute } from "./RunsRoute";
import { useFoldedGroups, useOpenedGroups, useRunFilters } from "./runFilterStore";
import { RunWire } from "./test-wire";

const container = (name: string, id: string, projectId?: string): ContainerInfo => ({
  id: id.repeat(64),
  name,
  image: "fake",
  state: "running",
  status: "Up",
  ports: "",
  ...(projectId ? { projectId } : {}),
});
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useRunFilters.getState().clear();
  useFoldedGroups.setState({ keys: new Set() });
  useOpenedGroups.setState({ keys: new Set() });
  useCurrentProject.setState({ id: "p", unlinked: false });
});
afterEach(() => {
  vi.useRealTimers();
  resetWorkbench();
  useCurrentProject.setState({ id: undefined });
});
function show(containers: ContainerInfo[], projectsUnavailable = false) {
  const wire = new RunWire();
  wire.containers = containers;
  wire.projectsUnavailable = projectsUnavailable;
  renderSection(<RunsRoute />, { client: wire.client });
  return wire;
}

test("the current project's containers come first and the rest wait in a collapsed group", async () => {
  const wire = show([
    container("other-db-1", "a", "q"),
    container("app-web-1", "b", "p"),
    container("tool-1", "c"),
    container("app-db-1", "d", "p"),
  ]);
  const section = await screen.findByRole("region", { name: "컨테이너" });
  const mine = await within(section).findByRole("table", { name: "단독 컨테이너 목록" });
  expect(within(mine).getByRole("button", { name: "app-web-1 로그" })).toBeVisible();
  expect(within(mine).getByRole("button", { name: "app-db-1 로그" })).toBeVisible();
  expect(within(mine).queryByText("other-db-1")).not.toBeInTheDocument();
  expect(within(mine).queryByText("tool-1")).not.toBeInTheDocument();
  expect(within(section).getByRole("heading", { name: "컨테이너 2" })).toBeVisible();

  const summary = within(section).getByText("다른 컨테이너 2개", { selector: "summary" });
  const group = summary.closest("details");
  expect(group).not.toHaveAttribute("open");
  // Still in the page, so nothing is lost: only folded away until asked for.
  expect(within(section).getByText("other-db-1")).not.toBeVisible();
  expect(within(section).getByText("tool-1")).not.toBeVisible();

  await userEvent.click(summary);
  expect(group).toHaveAttribute("open");
  const others = within(section).getByRole("table", { name: "다른 컨테이너 목록" });
  expect(within(others).getByRole("button", { name: "other-db-1 로그" })).toBeVisible();
  expect(within(others).getByRole("button", { name: "tool-1 로그" })).toBeVisible();
  expect(within(others).queryByText("app-web-1")).not.toBeInTheDocument();

  // A container of the folded group is still a full row: its log opens and its actions work.
  await userEvent.click(within(others).getByRole("button", { name: "other-db-1 로그" }));
  expect(await screen.findByRole("heading", { name: "other-db-1" })).toBeVisible();
  await userEvent.click(within(others).getByRole("button", { name: "tool-1 재시작" }));
  await waitFor(() => expect(wire.requests("runtime.container_action")).toHaveLength(1));
  expect(wire.request("runtime.container_action").params).toEqual({
    id: "c".repeat(64),
    action: "restart",
    expect: { state: "running" },
  });
});

test("the other containers stay open across scopes and filters", async () => {
  show([container("app-web-1", "b", "p"), container("tool-1", "c")]);
  const summary = () => screen.findByText("다른 컨테이너 1개", { selector: "summary" });
  await userEvent.click(await summary());
  // Each of these takes the group off the page: the whole scope has no such group.
  for (const [away, back] of [
    [() => useCurrentProject.getState().set(undefined), () => useCurrentProject.getState().set("p")],
    [() => useRunFilters.getState().set({ kind: "service" }), () => useRunFilters.getState().set({ kind: "" })],
    [() => useRunFilters.getState().set({ text: "app" }), () => useRunFilters.getState().set({ text: "" })],
  ]) {
    act(() => away!());
    await waitFor(() => expect(screen.queryByText(/다른 컨테이너/)).not.toBeInTheDocument());
    act(() => back!());
    expect((await summary()).closest("details")).toHaveAttribute("open");
  }
});

test("a project without containers shows its empty state and keeps the others folded", async () => {
  show([container("other-db-1", "a", "q"), container("tool-1", "c")]);
  const section = await screen.findByRole("region", { name: "컨테이너" });
  const summary = await within(section).findByText("다른 컨테이너 2개", { selector: "summary" });
  expect(within(section).getByRole("heading", { name: "컨테이너 0" })).toBeVisible();
  expect(within(section).getByText("현재 프로젝트의 컨테이너 없음")).toBeVisible();
  expect(within(section).queryByRole("table", { name: "단독 컨테이너 목록" })).not.toBeInTheDocument();
  expect(summary.closest("details")).not.toHaveAttribute("open");
  expect(within(section).getByText("other-db-1")).not.toBeVisible();

  await userEvent.click(summary);
  const others = within(section).getByRole("table", { name: "다른 컨테이너 목록" });
  expect(within(others).getByRole("button", { name: "other-db-1 로그" })).toBeVisible();
  expect(within(others).getByRole("button", { name: "tool-1 로그" })).toBeVisible();
});

test("a machine without containers keeps the plain empty state", async () => {
  const wire = show([]);
  const section = await screen.findByRole("region", { name: "컨테이너" });
  await waitFor(() => expect(wire.requests("runtime.containers")).not.toHaveLength(0));
  expect(await within(section).findByText("컨테이너 없음")).toBeVisible();
  expect(within(section).getByRole("heading", { name: "컨테이너 0" })).toBeVisible();
  expect(within(section).queryByText(/다른 컨테이너/)).not.toBeInTheDocument();
  expect(within(section).queryByText("현재 프로젝트의 컨테이너 없음")).not.toBeInTheDocument();
});

test("a project that owns every container shows no folded group", async () => {
  show([container("app-web-1", "b", "p")]);
  const section = await screen.findByRole("region", { name: "컨테이너" });
  expect(await within(section).findByRole("button", { name: "app-web-1 로그" })).toBeVisible();
  expect(within(section).queryByText(/다른 컨테이너/)).not.toBeInTheDocument();
});

test("a failed project lookup keeps every container visible without claiming the current project has none", async () => {
  show([container("tool-1", "c")], true);
  expect(await screen.findByText(/프로젝트 목록을 읽지 못해/)).toBeVisible();
  expect(screen.getByRole("button", { name: "tool-1 로그" })).toBeVisible();
  expect(screen.queryByText("현재 프로젝트의 컨테이너 없음")).not.toBeInTheDocument();
  expect(screen.queryByText(/다른 컨테이너/)).not.toBeInTheDocument();
});

test("an expanded group of other containers stays open across a refreshed listing", async () => {
  const scope = { kind: "project" as const, id: "p" };
  const rows = (items: ContainerInfo[]) => {
    const data = { available: true, items, projectsUnavailable: false };
    return (
      <ContainerSection
        read={{ data, state: "read", retry: () => {} }}
        view={containerView(data, scope, "", "")}
        scope={scope}
        filtered={false}
        projects={[]}
        busy={false}
        onAction={() => {}}
      />
    );
  };
  const initial = container("other-db", "a", "q");
  const { rerender } = render(rows([initial]));
  await userEvent.click(screen.getByText("다른 컨테이너 1개", { selector: "summary" }));
  rerender(rows([initial, container("new-db", "b", "q")]));
  expect(screen.getByRole("button", { name: "new-db 로그" })).toBeVisible();
});

const inState = (state: string, over: Partial<ContainerInfo> = {}, id = "a"): ContainerInfo => ({
  ...container(`${state}-1`, id, "p"),
  state,
  status: state,
  ...over,
});
const section = () => screen.findByRole("region", { name: "컨테이너" });
const button = (name: string) => screen.findByRole("button", { name });

test("without a registered project, [전체] shows a Compose group and a standalone one, and a name opens its pane", async () => {
  useCurrentProject.setState({ id: undefined });
  const wire = new RunWire();
  wire.projects = [];
  wire.containers = [
    {
      ...container("app-web-1", "a"),
      composeProject: "app",
      status: "Up 2 hours (healthy)",
      ports: "0.0.0.0:8080->80/tcp",
    },
    { ...container("app-db-1", "b"), composeProject: "app", state: "exited", status: "Exited (0) 1 hour ago" },
    { ...container("app-job-1", "c"), composeProject: "app" },
    container("tool-1", "d"),
  ];
  renderSection(<RunsRoute />, { client: wire.client });
  const found = await section();
  expect(await within(found).findByRole("table", { name: "app 컨테이너 목록" })).toBeVisible();
  expect(within(found).getByText("3개 중 2개 실행 중")).toBeVisible();
  expect(within(found).getByRole("table", { name: "단독 컨테이너 목록" })).toBeVisible();
  expect(within(found).getByRole("heading", { name: "컨테이너 4" })).toBeVisible();
  expect(within(found).getByText("실행 중 · Up 2 hours (healthy) · fake · 포트 8080")).toBeVisible();

  // A folded group stays folded across a scope, and is opened by the same press.
  await userEvent.click(within(found).getByText("app", { selector: "summary span" }));
  expect(within(found).getByText("app-web-1")).not.toBeVisible();
  act(() => useCurrentProject.setState({ id: "p" }));
  act(() => useCurrentProject.setState({ id: undefined }));
  expect(within(found).getByText("app-web-1")).not.toBeVisible();
  await userEvent.click(within(found).getByText("app", { selector: "summary span" }));

  await userEvent.click(await button("app-web-1 로그"));
  expect(await screen.findByRole("heading", { name: "app-web-1" })).toBeVisible();
  expect(wire.requests("runtime.container_action")).toHaveLength(0);
});

test("a row of [전체] names its project", async () => {
  useCurrentProject.setState({ id: undefined });
  const wire = new RunWire();
  wire.containers = [container("app-web-1", "a", "p")];
  wire.projects = [{ id: "p", name: "alpha", path: "/work/alpha", favorite: false, addedMs: 1 }];
  renderSection(<RunsRoute />, { client: wire.client });
  expect(await within(await section()).findByText("실행 중 · Up · fake · alpha")).toBeVisible();
});

test.each([
  [{ dockerMissing: "cliMissing" }, "Docker가 설치되어 있지 않습니다.", false],
  [{ dockerMissing: "daemonUnavailable" }, "Docker가 답하지 않습니다.", false],
  [{ containersError: "runtime.container_timeout" }, "Docker가 3초 안에 답하지 않았습니다.", true],
  [{ containersError: "runtime.container_failed" }, "컨테이너를 읽지 못했습니다.", true],
] as const)("Docker that answers %o says so, never that there is no container", async (answer, text, retry) => {
  const wire = new RunWire();
  Object.assign(wire, answer);
  renderSection(<RunsRoute />, { client: wire.client });
  const found = await section();
  expect(await within(found).findByText(text)).toBeVisible();
  expect(within(found).queryByText(/컨테이너 없음/)).toBeNull();
  expect(within(found).queryByText(/에 읽은 목록입니다/)).toBeNull();
  expect(within(found).queryByRole("button", { name: "다시 시도" }) !== null).toBe(retry);
  expect(within(found).getByRole("heading", { name: "컨테이너" })).toBeVisible();
});

test("a read that fails keeps the rows and says when they were read", async () => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 11, 24, 15, 12));
  const wire = show([container("app-web-1", "a", "p")]);
  await button("app-web-1 로그");
  vi.setSystemTime(new Date(2026, 11, 24, 15, 20));
  wire.containersError = "runtime.container_timeout";
  await userEvent.click(await button("app-web-1 재시작"));
  await waitFor(() => expect(wire.requests("runtime.container_action")).toHaveLength(1));
  act(() => wire.reply("runtime.container_action", { id: "a".repeat(64), action: "restart", undo: null }));
  const found = await section();
  expect(await within(found).findByText("Docker가 3초 안에 답하지 않았습니다.")).toBeVisible();
  expect(within(found).getByText("15:12에 읽은 목록입니다.")).toBeVisible();
  expect(within(found).getByRole("button", { name: "app-web-1 로그" })).toBeVisible();
  await waitFor(async () => expect(await button("app-web-1 중지")).toBeEnabled());

  // Docker that stops answering is an answer without rows: the earlier ones stay as well.
  wire.containersError = undefined;
  wire.dockerMissing = "daemonUnavailable";
  await userEvent.click(within(found).getByRole("button", { name: "다시 시도" }));
  expect(await within(found).findByText("Docker가 답하지 않습니다.")).toBeVisible();
  expect(within(found).getByText("15:12에 읽은 목록입니다.")).toBeVisible();
  expect(within(found).getByRole("button", { name: "app-web-1 로그" })).toBeVisible();
});

test.each([
  ["paused", "stop", "중지"],
  ["created", "start", "시작"],
  ["restarting", "stop", "중지"],
])("a %s row sends its own state with [%s]", async (state, action, label) => {
  const wire = show([inState(state)]);
  await userEvent.click(await button(`${state}-1 ${label}`));
  await waitFor(() => expect(wire.requests("runtime.container_action")).toHaveLength(1));
  expect(wire.request("runtime.container_action").params).toEqual({ id: "a".repeat(64), action, expect: { state } });
});

test("a paused row has only [시작] off and says how to resume", async () => {
  show([inState("paused")]);
  expect(await button("paused-1 시작")).toBeDisabled();
  expect(await button("paused-1 중지")).toBeEnabled();
  expect(await button("paused-1 재시작")).toBeEnabled();
  expect((await button("paused-1 로그")).closest("tr")).toHaveAttribute(
    "title",
    "다시 이으려면 터미널에서 docker unpause를 실행하세요.",
  );
});

test.each(["dead", "hibernating"])("a %s row has all three buttons off", async (state) => {
  show([inState(state)]);
  for (const label of ["시작", "중지", "재시작"]) expect(await button(`${state}-1 ${label}`)).toBeDisabled();
});

test.each([
  [{ code: "runtime.container_gone" }, "누른 컨테이너가 없어졌습니다. 새로 읽은 목록에서 다시 선택해 주세요."],
  [
    { code: "runtime.container_changed", detail: { name: "app-web-1", state: "paused" } },
    "‘app-web-1’ 컨테이너의 상태가 그사이 바뀌었습니다. 새로 읽은 목록에서 지금 상태를 확인하고 다시 눌러 주세요. 지금은 일시중지됨입니다.",
  ],
])("a late refusal %o touches no other row and reads at once", async (error, text) => {
  const wire = show([container("app-web-1", "a", "p")]);
  await userEvent.click(await button("app-web-1 중지"));
  await waitFor(() => expect(wire.requests("runtime.container_action")).toHaveLength(1));
  // While the answer is held, a new container takes the name and the list is read.
  wire.containers = [{ ...container("app-web-1", "e", "p"), image: "rebuilt" }];
  act(() => useRunFilters.getState().set({ kind: "service" }));
  act(() => useRunFilters.getState().set({ kind: "" }));
  expect(await screen.findByText(/rebuilt/)).toBeVisible();
  const reads = wire.requests("runtime.containers").length;
  act(() => wire.deliver({ type: "response", id: wire.request("runtime.container_action").id, error }));
  expect(await screen.findByText(text)).toBeVisible();
  await waitFor(() => expect(wire.requests("runtime.containers").length).toBeGreaterThan(reads));
  await waitFor(async () => expect(await button("app-web-1 중지")).toBeEnabled());
  expect(wire.requests("runtime.container_action")).toHaveLength(1);
  expect(wire.request("runtime.container_action").params).toMatchObject({ id: "a".repeat(64) });
});

const unread = () => {
  const wire = new RunWire();
  wire.projectsUnavailable = true;
  wire.containers = [container("one", "a"), container("two", "b")];
  return wire;
};

test.each([undefined, "p"])("an unread project list is one group of unknown owner (scope %s)", async (id) => {
  useCurrentProject.setState({ id });
  renderSection(<RunsRoute />, { client: unread().client });
  const found = await section();
  expect(await within(found).findByText("소속 확인 불가 2개")).toBeVisible();
  expect(within(found).getByRole("button", { name: "one 로그" })).toBeVisible();
  expect(within(found).getByText("프로젝트 목록을 읽지 못해 컨테이너를 모두 함께 표시합니다.")).toBeVisible();
});

test.each([
  [true, "프로젝트 목록을 읽지 못해 어느 컨테이너가 미연결인지 알 수 없습니다."],
  [false, "Docker가 답하지 않습니다."],
])("[미연결] claims nothing it did not read (project list unread: %s)", async (projectList, text) => {
  useCurrentProject.getState().showUnlinked();
  const wire = projectList ? unread() : new RunWire();
  if (!projectList) wire.dockerMissing = "daemonUnavailable";
  renderSection(<RunsRoute />, { client: wire.client });
  expect(await within(await section()).findByText(text)).toBeVisible();
  await waitFor(() => expect(wire.requests("observe.units")).toHaveLength(1));
  expect(screen.queryByRole("button", { name: / 로그$/ })).toBeNull();
  expect(screen.queryByText("미연결 항목이 없습니다.")).toBeNull();
});

test("the name and state filters act on containers and Compose names", async () => {
  useCurrentProject.setState({ id: undefined });
  show([
    { ...container("web-1", "a"), composeProject: "Shop" },
    { ...container("db-1", "b"), composeProject: "Shop", state: "exited", status: "Exited (1) now" },
    container("tool-1", "c"),
  ]);
  await button("tool-1 로그");
  const shown = () =>
    screen.queryAllByRole("button", { name: / 로그$/ }).map((item) => item.getAttribute("aria-label"));
  act(() => useRunFilters.getState().set({ text: "shop", kind: "container" }));
  expect(shown()).toEqual(["db-1 로그", "web-1 로그"]);
  act(() => useRunFilters.getState().set({ state: "failed" }));
  expect(shown()).toEqual(["db-1 로그"]);
  // The count of a group is of the group, not of what the filter left of it.
  expect(screen.getByText("2개 중 1개 실행 중")).toBeVisible();
  expect(screen.queryByText("조건에 맞는 항목이 없습니다.")).toBeNull();
  act(() => useRunFilters.getState().set({ text: "nothing" }));
  expect(await screen.findByText("조건에 맞는 항목이 없습니다.")).toBeVisible();
  expect(screen.queryByRole("region", { name: "컨테이너" })).toBeNull();
});

test("another type does not read containers", async () => {
  useRunFilters.setState({ kind: "service" });
  const wire = show([container("web-1", "a", "p")]);
  expect(await button("web 로그")).toBeVisible();
  expect(screen.queryByRole("region", { name: "컨테이너" })).toBeNull();
  expect(wire.requests("runtime.containers")).toHaveLength(0);
  expect(wire.requests("observe.units")).toHaveLength(0);
});

test("a held container restart cannot adopt a changed expected state", async () => {
  const scope = { kind: "all" } as const;
  const action = vi.fn();
  const page = (state: string) => {
    const data = { available: true, items: [inState(state, { name: "web" })], projectsUnavailable: false };
    return (
      <ContainerSection
        read={{ data, state: "read", retry: () => {} }}
        view={containerView(data, scope, "", "")}
        scope={scope}
        filtered={false}
        projects={[]}
        busy={false}
        onAction={action}
      />
    );
  };
  const view = render(page("running"));
  const user = userEvent.setup();
  const restart = () => screen.getByRole("button", { name: "web 재시작" });
  const before = restart();
  await user.pointer({ target: before, keys: "[MouseLeft>]" });
  view.rerender(page("restarting"));
  await user.pointer({ target: restart(), keys: "[/MouseLeft]" });
  expect(restart()).not.toBe(before);
  expect(action).not.toHaveBeenCalled();
});
