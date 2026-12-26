import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Definition, OverviewRow, Run } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { NotificationCenter } from "../notifications/NotificationCenter";
import { useNotifications } from "../notifications/store";
import { useCurrentProject } from "../projects/store";
import { projects } from "../projects/test-wire";
import { trustPreview } from "../projects/trust-fixtures";
import { RunsRoute } from "./RunsRoute";
import { useExpandedRows, useRunFilters } from "./runFilterStore";
import { revealRun, useRunReveal } from "./runReveal";
import { useSystemView } from "./systemView";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: "p", unlinked: false });
  useSystemView.setState({ view: "ports" });
  useRunReveal.setState({ target: undefined });
  useRunFilters.getState().clear();
  useExpandedRows.setState({ keys: new Set() });
});
afterEach(() => {
  cleanup();
  resetWorkbench();
  useNotifications.getState().clear();
  useToasts.setState({ items: [] });
  useCurrentProject.setState({ id: undefined, unlinked: false });
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
});

const definition = (id: string): Definition => ({ ...serviceDefinition, def: { ...serviceDefinition.def, id } });
const runOf = (defId: string, id: string, over: Partial<Run> = {}): Run => ({ ...runFixture, id, defId, ...over });
/** Three definitions with a run each. */
function threeRuns() {
  const wire = new RunWire();
  wire.defs = ["web", "api", "db"].map(definition);
  wire.runs = [runOf("web", "run-1"), runOf("api", "run-2", { pid: 222 }), runOf("db", "run-3", { pid: 333 })];
  wire.records = Object.fromEntries(wire.runs.map((run) => [run.id, run]));
  return wire;
}
async function show(wire: RunWire, path?: string) {
  const view = renderSection(<RunsRoute />, { client: wire.client, path });
  await screen.findByRole("complementary", { name: "목록" });
  return view;
}
const shown = () => activePane(useWorkbench.getState().layout);
const list = () => within(screen.getByRole("complementary", { name: "목록" }));
const row = (name: string) => list().findByRole("button", { name: `${name} 로그` });

const reads = (wire: RunWire) => wire.requests("runtime.overview").length;
const choose = (name: string, value: string) => userEvent.selectOptions(screen.getByRole("combobox", { name }), value);
const scopeTo = (id: string | undefined) => act(() => useCurrentProject.getState().set(id));

test("containers alone ask the daemon for no overview, and [필터 지우기] brings everything back", async () => {
  useRunFilters.setState({ kind: "container" });
  const wire = new RunWire();
  await show(wire);
  expect(await list().findByRole("button", { name: "owned-container 로그" })).toBeVisible();
  expect(list().queryByRole("button", { name: "web 로그" })).toBeNull();
  expect(reads(wire)).toBe(0);
  await userEvent.type(list().getByRole("searchbox", { name: "실행 찾기" }), "nothing");
  await choose("유형", "");
  expect(await list().findByText("조건에 맞는 항목이 없습니다.")).toBeVisible();
  await userEvent.click(list().getByRole("button", { name: "필터 지우기" }));
  expect(await row("web")).toBeVisible();
  expect(list().queryByText("조건에 맞는 항목이 없습니다.")).toBeNull();
});

test("the daemon is asked for the typed name, state and kind", async () => {
  const wire = threeRuns();
  await show(wire);
  await row("web");
  await userEvent.type(list().getByRole("searchbox", { name: "실행 찾기" }), "ap");
  await choose("상태", "live");
  await choose("유형", "service");
  await waitFor(() =>
    expect(wire.request("runtime.overview", -1).params).toMatchObject({
      text: "ap",
      states: ["live"],
      kinds: ["service"],
    }),
  );
  await waitFor(() => expect(list().queryByRole("button", { name: "web 로그" })).toBeNull());
  expect(await row("api")).toBeVisible();
});

test("a scope switch leaves the pane, the filter and the opened rows, and reads the run no more", async () => {
  const wire = new RunWire();
  wire.runs = [runOf("web", "run-1"), runOf("web", "run-2")];
  await show(wire);
  await userEvent.type(list().getByRole("searchbox", { name: "실행 찾기" }), "we");
  await userEvent.click(await row("web"));
  await userEvent.click(list().getByRole("button", { name: "실행 중 1개 더" }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  const gets = wire.requests("runtime.get").length;
  scopeTo("q");
  await waitFor(() =>
    expect(wire.request("runtime.overview", -1).params).toMatchObject({ scope: { id: "q" }, text: "we" }),
  );
  expect(list().getByRole("searchbox", { name: "실행 찾기" })).toHaveValue("we");
  scopeTo("p");
  expect(await list().findByRole("button", { name: "실행 중 1개 더" })).toHaveAttribute("aria-expanded", "true");
  expect(wire.requests("runtime.get")).toHaveLength(gets);
  expect(wire.requests("logs.open")).toHaveLength(1);
});

test("rows of another scope go at once", async () => {
  const wire = new RunWire();
  await show(wire);
  await row("web");
  wire.holdOverview = true;
  scopeTo("q");
  expect(list().queryByRole("button", { name: "web 로그" })).toBeNull();
  expect(list().getByText("실행 목록을 불러오는 중…")).toBeVisible();
});

test("a failed read keeps the rows, says when they were read and keeps the pressed one by ID", async () => {
  const wire = threeRuns();
  wire.readMs = new Date(2026, 11, 24, 15, 12).getTime();
  await show(wire);
  await userEvent.click(await row("api"));
  wire.defs = [...wire.defs].reverse();
  wire.readMs += 1;
  act(() => wire.changed("2"));
  await waitFor(() => expect(list().getAllByRole("button", { name: / 로그$/ })[0]).toHaveAccessibleName("db 로그"), {
    timeout: 3_000,
  });
  expect(await row("api")).toHaveAttribute("aria-pressed", "true");
  expect(await row("db")).toHaveAttribute("aria-pressed", "false");
  wire.holdOverview = true;
  const before = reads(wire);
  act(() => wire.changed("3"));
  await waitFor(() => expect(reads(wire)).toBe(before + 1), { timeout: 3_000 });
  await act(async () => wire.fail("runtime.overview"));
  expect(await list().findByText("실행 목록을 다시 읽지 못했습니다. 15:12에 읽은 내용입니다.")).toBeVisible();
  expect(await row("web")).toBeVisible();
  wire.holdOverview = false;
  await userEvent.click(list().getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(list().queryByText(/다시 읽지 못했습니다/)).toBeNull());
});

test("a failed first read says so and reads again on request", async () => {
  const wire = new RunWire();
  wire.holdOverview = true;
  await show(wire);
  await waitFor(() => expect(reads(wire)).toBeGreaterThan(0));
  // The subscriptions' acknowledgements ask for one more, a second apart at most: fail that one too.
  for (let attempt = 0; attempt < 2; attempt++) {
    await act(async () => wire.fail("runtime.overview"));
    await act(() => new Promise((done) => setTimeout(done, 1_200)));
  }
  expect(list().getByText("실행 목록을 불러오지 못했습니다. 저장된 정의는 유지됩니다.")).toBeVisible();
  wire.holdOverview = false;
  await userEvent.click(list().getByRole("button", { name: "다시 불러오기" }));
  expect(await row("web")).toBeVisible();
});

test("an open approval stays across a scope switch and starts the pressed project's task once", async () => {
  const wire = new RunWire();
  wire.runs = [];
  wire.defs = [{ ...serviceDefinition, source: "projectFile" }];
  wire.trust = "approval_required";
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "web 시작" }));
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  act(() => wire.reject("runtime.start", "projects.trust_required"));
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  act(() => wire.reply("projects.trust_preview", trustPreview("p", { runDefinitions: [serviceDefinition.def] })));
  await screen.findByRole("button", { name: "명령 실행 승인" });
  scopeTo("q");
  await userEvent.click(screen.getByRole("button", { name: "명령 실행 승인" }));
  await waitFor(() => expect(wire.requests("projects.trust_approve")).toHaveLength(1));
  act(() => wire.reply("projects.trust_approve", { rev: "2" }));
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(2));
  expect(wire.request("runtime.start", -1).params).toMatchObject({ projectId: "p", id: "web" });
});

test("a definition dialog keeps its text across a scope switch and saves to the project it opened for", async () => {
  const wire = new RunWire();
  await show(wire);
  await userEvent.click(list().getByRole("button", { name: "작업 추가 ▾" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "직접 추가" }));
  const name = await screen.findByLabelText("작업 이름 (식별자)");
  await userEvent.clear(name);
  await userEvent.type(name, "lint");
  await userEvent.type(screen.getByRole("textbox", { name: "명령" }), "pnpm lint");
  scopeTo("q");
  expect(screen.getByLabelText("작업 이름 (식별자)")).toHaveValue("lint");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect(wire.request("runtime.define").params).toMatchObject({ projectId: "p" });
});

test("in every project a new definition first asks where, and the scope stays", async () => {
  useCurrentProject.setState({ id: undefined, unlinked: false });
  const wire = new RunWire();
  wire.projects = projects;
  await show(wire);
  await userEvent.click(list().getByRole("button", { name: "작업 추가 ▾" }));
  expect(screen.queryByRole("menuitem", { name: "자동 감지 제안" })).toBeNull();
  await userEvent.click(await screen.findByRole("menuitem", { name: "직접 추가" }));
  const dialog = await screen.findByRole("dialog", { name: "작업을 둘 곳" });
  const places = within(dialog).getByRole("combobox", { name: "작업을 둘 곳" });
  await within(places).findByRole("option", { name: "family" });
  await userEvent.selectOptions(places, "family");
  await userEvent.click(within(dialog).getByRole("button", { name: "계속" }));
  await userEvent.type(await screen.findByLabelText("작업 이름 (식별자)"), "lint");
  expect(wire.request("runtime.list", -1).params).toMatchObject({ projectId: "b" });
  expect(useCurrentProject.getState().id).toBeUndefined();
});

test("the suggestions of one project leave with its scope", async () => {
  const wire = new RunWire();
  await show(wire);
  await userEvent.click(list().getByRole("button", { name: "작업 추가 ▾" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "자동 감지 제안" }));
  expect(await screen.findByRole("region", { name: "자동 감지 제안" })).toBeVisible();
  scopeTo("q");
  expect(screen.queryByRole("region", { name: "자동 감지 제안" })).toBeNull();
  scopeTo("p");
  expect(screen.queryByRole("region", { name: "자동 감지 제안" })).toBeNull();
});

test("without a project the list says what would appear here and still shows the containers", async () => {
  useCurrentProject.setState({ id: undefined, unlinked: false });
  const wire = new RunWire();
  wire.projects = [];
  wire.defs = [];
  wire.runs = [];
  await show(wire);
  expect(await list().findByText("프로젝트를 추가하면 서비스와 작업이 여기에 보입니다.")).toBeVisible();
  expect(list().getByText("등록된 프로젝트가 없습니다")).toBeVisible();
  expect(await list().findByRole("button", { name: "owned-container 로그" })).toBeVisible();
});

test.each([
  ["a container of no project", false, ["loose 로그"], false],
  ["nothing without a project", false, [], true],
  ["an unread project list", true, [], false],
])("[미연결] with %s", async (_, projectsUnavailable, buttons, saysNothing) => {
  useCurrentProject.getState().showUnlinked();
  const wire = new RunWire();
  wire.projectsUnavailable = projectsUnavailable;
  const [owned] = wire.containers;
  if (buttons.length || projectsUnavailable)
    wire.containers.push({ ...owned!, id: "b".repeat(64), name: "loose", projectId: undefined });
  await show(wire);
  await waitFor(() => expect(wire.requests("runtime.containers")).toHaveLength(1));
  await waitFor(() => expect(wire.requests("runtime.overview").length).toBeGreaterThan(0));
  if (saysNothing) expect(await list().findByText("미연결 항목이 없습니다.")).toBeVisible();
  else expect(list().queryByText("미연결 항목이 없습니다.")).toBeNull();
  for (const name of buttons) expect(await list().findByRole("button", { name })).toBeVisible();
  expect(list().queryAllByRole("button", { name: / 로그$/ })).toHaveLength(buttons.length);
  expect(list().queryByRole("region", { name: "서비스" })).toBeNull();
});

test.each(["수정", "삭제"])("[%s] of a definition that is gone by now says so and reads again", async (name) => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "web 더 보기" }));
  wire.defs = [];
  await userEvent.click(await screen.findByRole("menuitem", { name }));
  expect(await list().findByText("그사이 없어진 정의입니다. 목록을 다시 읽었습니다.")).toBeVisible();
  expect(screen.queryByRole("dialog")).toBeNull();
  await waitFor(() => expect(list().queryByRole("button", { name: "web 시작" })).toBeNull());
});

test("[수정] opens the definition read at the press, for its own project, and it stays across a scope", async () => {
  const wire = new RunWire();
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "web 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "수정" }));
  expect(await screen.findByRole("heading", { name: "작업 수정" })).toBeVisible();
  expect(wire.request("runtime.list").params).toEqual({ projectId: "p", cursor: null });
  scopeTo("q");
  expect(screen.getByLabelText("작업 이름 (식별자)")).toHaveValue("web");
});

test("a revealed row that a filter hides clears the filter", async () => {
  const wire = threeRuns();
  await show(wire);
  await userEvent.type(list().getByRole("searchbox", { name: "실행 찾기" }), "web");
  await waitFor(() => expect(list().queryByRole("button", { name: "api 로그" })).toBeNull());
  act(() => revealRun({ kind: "project", id: "p" }, "api"));
  await waitFor(async () => expect(await row("api")).toHaveAttribute("aria-current", "true"), { timeout: 3_000 });
  expect(list().getByRole("searchbox", { name: "실행 찾기" })).toHaveValue("");
  expect(shown()).toEqual({ kind: "run", id: "run-2" });
});

test("an unread project is named, never as one with nothing registered", async () => {
  const wire = new RunWire();
  wire.defs = [];
  wire.runs = [];
  wire.projects = [{ id: "p", name: "alpha", path: "/work/alpha", favorite: false, addedMs: 1 }];
  wire.unavailable = [{ owner: { kind: "project", id: "p" }, reason: { kind: "config" } }];
  await show(wire);
  expect(await list().findByText("읽지 못한 프로젝트 1곳")).toBeVisible();
  expect(list().getByText("alpha: .devbox/devbox.toml을 읽을 수 없습니다. 실행 중인 것만 보입니다.")).toBeVisible();
  expect(list().queryByText(/등록된 .* 없음/)).toBeNull();
  await userEvent.type(list().getByRole("searchbox", { name: "실행 찾기" }), "zz");
  expect(await list().findByText("읽은 곳에는 조건에 맞는 항목이 없습니다.")).toBeVisible();
});

test("the answer of a start is read at once, inside the second the pacer would wait", async () => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  const start = await list().findByRole("button", { name: "web 시작" });
  // Let the first reads and their interval pass, then begin a new interval with an event.
  await act(() => new Promise((done) => setTimeout(done, 1_200)));
  await userEvent.click(start);
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  const before = reads(wire);
  await act(async () => wire.changed("2"));
  expect(reads(wire)).toBe(before + 1);
  await act(async () => wire.reply("runtime.start", runOf("web", "run-9")));
  expect(reads(wire)).toBe(before + 2);
});

test("an address from [미연결] still shows the row of its task", async () => {
  useCurrentProject.getState().showUnlinked();
  const wire = threeRuns();
  await show(wire, "/runs?projectId=p&task=api");
  await waitFor(async () => expect(await row("api")).toHaveAttribute("aria-current", "true"), { timeout: 3_000 });
  await waitFor(() => expect(shown()).toEqual({ kind: "run", id: "run-2" }));
});

const personalRow = (id: string, over: Partial<OverviewRow> = {}): OverviewRow => ({
  owner: { kind: "personal" },
  group: "task",
  id,
  definition: { state: "known", source: "thisPc", needsApproval: false },
  others: [],
  otherCount: 0,
  ...over,
});

test("the notice of a changed personal schedule leaves the project's scope and marks its row", async () => {
  const wire = new RunWire();
  const schedule = { task: "backup", cron: "0 3 * * *" };
  wire.rows = [
    personalRow("nightly", { group: "schedule", schedule }),
    // The same name in the project that was on screen is another schedule.
    { ...personalRow("nightly", { group: "schedule", schedule }), owner: { kind: "project", id: "p" } },
  ];
  useNotifications.getState().push({
    key: "run:schedule-personal-nightly-1000",
    id: "schedule-personal-nightly-1000",
    kind: "run",
    title: "내용이 바뀐 예약을 실행하지 않음",
    body: "nightly",
    target: { to: "/runs", search: { owner: "personal", task: "nightly" } },
  });
  renderSection(
    <>
      <NotificationCenter />
      <RunsRoute />
    </>,
    { client: wire.client },
  );
  const marked = () => [...document.querySelectorAll('[aria-current="true"]')];
  await waitFor(() => expect(reads(wire)).toBeGreaterThan(0));
  await userEvent.click(screen.getByRole("button", { name: "알림 1개" }));
  await userEvent.click(screen.getByRole("button", { name: /내용이 바뀐 예약을 실행하지 않음/ }));
  expect(useCurrentProject.getState()).toMatchObject({ id: undefined, unlinked: true });
  expect(wire.request("runtime.overview", -1).params).toMatchObject({ scope: { kind: "unlinked" } });
  await waitFor(() => expect(marked()).toHaveLength(1), { timeout: 3_000 });
  expect(marked()[0]).toHaveTextContent("nightly");
  expect(list().queryByText("미연결 항목이 없습니다.")).toBeNull();
});

test("an address of a personal task stays in [전체] and takes the personal row of that name", async () => {
  useCurrentProject.setState({ id: undefined, unlinked: false });
  const wire = new RunWire();
  const mine = runOf("api", "mine", { projectId: null });
  wire.rows = [
    { ...personalRow("api", { run: { run: runOf("api", "run-2") } }), owner: { kind: "project", id: "p" } },
    personalRow("api", { run: { run: mine } }),
  ];
  wire.records = { mine };
  await show(wire, "/runs?owner=personal&task=api");
  await waitFor(() => expect(shown()).toEqual({ kind: "run", id: "mine" }), { timeout: 3_000 });
  expect(useCurrentProject.getState()).toMatchObject({ id: undefined, unlinked: false });
});

test("a definition read that gets no answer is given up, and the next press reads again", async () => {
  const wire = new RunWire();
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "web 더 보기" }));
  wire.holdList = true;
  await userEvent.click(await screen.findByRole("menuitem", { name: "수정" }));
  await waitFor(() => expect(wire.requests("runtime.list")).toHaveLength(1));
  const { id } = wire.request("runtime.list");
  await waitFor(() => expect(wire.sent).toContainEqual({ type: "cancel", id }), { timeout: 7_000 });
  await act(async () => wire.deliver({ type: "response", id, error: { code: "cancelled" } }));
  expect(await list().findByText("폴더가 제때 답하지 않았습니다.")).toBeVisible();
  wire.holdList = false;
  await userEvent.click(list().getByRole("button", { name: "web 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "수정" }));
  expect(await screen.findByRole("heading", { name: "작업 수정" })).toBeVisible();
});

test.each(["pointer", "keyboard"])("held %s cannot turn a stop into a start", async (mode) => {
  const wire = new RunWire();
  await show(wire);
  const user = userEvent.setup();
  const stop = await list().findByRole("button", { name: "web 중지" });
  stop.focus();
  if (mode === "pointer") await user.pointer({ target: stop, keys: "[MouseLeft>]" });
  else await user.keyboard("[Space>]");
  wire.runs = [{ ...runFixture, state: "stopped" }];
  act(() => wire.changed("2"));
  const start = await list().findByRole("button", { name: "web 시작" });
  if (mode === "pointer") await user.pointer({ target: start, keys: "[/MouseLeft]" });
  else await user.keyboard("[/Space]");
  expect(start).not.toBe(stop);
  expect(wire.requests("runtime.start")).toHaveLength(0);
  expect(wire.requests("runtime.stop")).toHaveLength(0);
});
test("an open menu and the log button retire with their run", async () => {
  const wire = new RunWire();
  await show(wire);
  const log = await row("web");
  await userEvent.click(list().getByRole("button", { name: "web 더 보기" }));
  await screen.findByRole("menuitem", { name: "재시작" });
  wire.runs = [{ ...runFixture, id: "next", restarts: 3 }];
  act(() => wire.changed("2"));
  await screen.findByText(/재시작 3회/);
  expect(screen.queryByRole("menuitem", { name: "재시작" })).toBeNull();
  expect(await row("web")).not.toBe(log);
});
function twoProjects(same = false) {
  useCurrentProject.setState({ id: undefined, unlinked: false });
  const wire = new RunWire();
  wire.projects = projects.map((p) => ({ ...p, name: same ? "alpha" : p.name }));
  wire.rows = projects.map(({ id }) => ({
    owner: { kind: "project", id },
    group: "service",
    id: "web",
    definition: { state: "known", source: "thisPc", needsApproval: false },
    others: [],
    otherCount: 0,
  }));
  wire.runs = [];
  return wire;
}
test.each(["삭제", "수정"])("a delayed lookup loses to the latest %s choice", async (name) => {
  const wire = twoProjects();
  wire.holdList = true;
  await show(wire);
  for (const p of projects) {
    await userEvent.click(await list().findByRole("button", { name: `web · ${p.name} 더 보기` }));
    await userEvent.click(await screen.findByRole("menuitem", { name }));
    await waitFor(() => expect(wire.request("runtime.list", -1).params).toMatchObject({ projectId: p.id }));
  }
  const result = { rev: "2", defs: wire.defs, shadowed: [], runs: [], nextCursor: null, trust: "not_required" };
  act(() => wire.reply("runtime.list", result));
  const dialog = await screen.findByRole("dialog");
  act(() => wire.deliver({ type: "response", id: wire.request("runtime.list").id, result }));
  expect(dialog).toHaveTextContent("family");
  expect(dialog).toHaveTextContent("/fixture/family");
  expect(dialog).not.toHaveTextContent("/fixture/devbox");
});
test("same-name owners show paths and removal forces a fresh choice", async () => {
  const wire = twoProjects(true);
  await show(wire);
  await list().findByRole("button", { name: /family.*시작/ });
  for (const p of projects) {
    expect(list().getByText(new RegExp(p.path))).toBeVisible();
    expect(list().getByTitle(new RegExp(p.path))).toBeVisible();
  }
  await userEvent.click(list().getByRole("button", { name: "작업 추가 ▾" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "직접 추가" }));
  const select = await screen.findByRole("combobox", { name: "작업을 둘 곳" });
  expect(select).toHaveTextContent("/fixture/family");
  await userEvent.selectOptions(select, "project:b");
  wire.rev = "2";
  wire.projects = wire.projects!.slice(0, 1);
  act(() => {
    wire.close();
    wire.connect();
  });
  await waitFor(() => expect(select).toHaveValue(""));
  const next = screen.getByRole("button", { name: "계속" });
  expect(next).toBeDisabled();
  await userEvent.selectOptions(select, "project:a");
  expect(next).toBeEnabled();
});

test("a held schedule start cannot follow a different task", async () => {
  const wire = new RunWire();
  const schedule = (task: string) =>
    ({
      source: "thisPc",
      def: { kind: "schedule", id: "nightly", task, cron: "0 0 * * *", tz: null, missed: "skip" },
    }) as const;
  wire.defs = [schedule("old")];
  await show(wire);
  const user = userEvent.setup();
  const before = await list().findByRole("button", { name: "nightly 시작" });
  await user.pointer({ target: before, keys: "[MouseLeft>]" });
  wire.defs = [schedule("new")];
  act(() => wire.changed("2"));
  await list().findByText(/작업 new/);
  const after = list().getByRole("button", { name: "nightly 시작" });
  await user.pointer({ target: after, keys: "[/MouseLeft]" });
  expect(after).not.toBe(before);
  expect(wire.requests("runtime.start")).toHaveLength(0);
});
