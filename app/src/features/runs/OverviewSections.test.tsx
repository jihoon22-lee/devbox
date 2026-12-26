import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ErrorCode } from "../../rpc/client";
import type { AgentTask, OverviewRow, Run } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useToasts } from "../../ui";
import { ToastHost } from "../../ui/Toast";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { task } from "../agents/test-fixtures";
import { useCurrentProject } from "../projects/store";
import { trustPreview } from "../projects/trust-fixtures";
import { RunStopUndo } from "./RunStopUndo";
import { RunsRoute } from "./RunsRoute";
import { useExpandedRows } from "./runFilterStore";
import { runPlace } from "./runPresentation";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

// Every row's name cell draws one status dot.
const drawn = vi.hoisted(() => ({ count: 0 }));
vi.mock("../../ui/StatusDot", async (original) => {
  const { StatusDot } = await original<typeof import("../../ui/StatusDot")>();
  return {
    StatusDot: (props: Parameters<typeof StatusDot>[0]) => {
      drawn.count++;
      return <StatusDot {...props} />;
    },
  };
});

function show(wire: RunWire) {
  return renderSection(
    <>
      <RunStopUndo />
      <RunsRoute />
    </>,
    { client: wire.client },
  );
}
/** Nothing opens by itself: the row is what opens a run. */
const press = async () => userEvent.click(await screen.findByRole("button", { name: "web 로그" }));
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: "p", unlinked: false });
  useExpandedRows.setState({ keys: new Set() });
});
afterEach(() => {
  cleanup();
  resetWorkbench();
  useCurrentProject.setState({ id: undefined });
  for (const toast of useToasts.getState().items) useToasts.getState().dismiss(toast.id);
});
test("open_run_detail_follows_restart and retains a selected run beyond the latest page", async () => {
  const wire = new RunWire();
  show(wire);
  await press();
  expect(await screen.findByText("PID 111")).toBeVisible();
  // The pane keeps its run although the list's latest one is a newer one now.
  wire.selected = { ...runFixture, pid: 777, restarts: 2, attemptId: "attempt-2" };
  wire.runs = [{ ...runFixture, id: "newer-run" }];
  act(() => wire.changed("2"));
  expect(await screen.findByText("PID 777")).toBeVisible();
  expect(screen.getByText("재시작 2회")).toBeVisible();
  expect(wire.request("runtime.get", -1).params).toEqual({ runId: "run-1" });
});
test("start_with_stale_trust_shows_preview_then_retries_once with visible controls", async () => {
  const wire = new RunWire();
  wire.runs = [];
  wire.defs = [{ ...serviceDefinition, source: "projectFile" }];
  wire.trust = "approval_required";
  show(wire);
  const start = await screen.findByRole("button", { name: "web 시작" });
  expect(screen.getByText("실행 전 승인 필요")).toBeVisible();
  await userEvent.click(start);
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  act(() => wire.reject("runtime.start", "projects.trust_required"));
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  expect(wire.request("projects.trust_preview").params).toMatchObject({ operation: "run", id: "p" });
  act(() =>
    wire.reply(
      "projects.trust_preview",
      trustPreview("p", { runDefinitions: [{ ...serviceDefinition.def, command: "echo \u202eowned" }] }),
    ),
  );
  expect(await screen.findByText("echo \\u202Eowned")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "명령 실행 승인" }));
  await waitFor(() => expect(wire.requests("projects.trust_approve")).toHaveLength(1));
  act(() => wire.reply("projects.trust_approve", { rev: "2" }));
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(2));
  act(() => wire.reject("runtime.start", "projects.trust_preview_stale"));
  await screen.findByRole("alert");
  expect(wire.requests("runtime.start")).toHaveLength(2);
  expect(wire.requests("projects.trust_preview")).toHaveLength(1);
});
test.each([
  ["runtime.windows_copy_busy", "dotnet build-server shutdown"],
  ["windows.config_invalid", "설정 → 앱 진단 → [다시 설정]을 눌러 주세요."],
])("a failed start shows the title and the next action of its code (%s)", async (code, action) => {
  const wire = new RunWire();
  wire.runs = [];
  show(wire);
  await userEvent.click(await screen.findByRole("button", { name: "web 시작" }));
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  act(() => wire.reject("runtime.start", code));
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(messageFor(code as ErrorCode).title);
  expect(alert).toHaveTextContent(action);
});
test("this PC start avoids approval and service stop undo restarts the same run with current trust", async () => {
  const wire = new RunWire();
  show(wire);
  await press();
  await screen.findByText("PID 111");
  await userEvent.click(screen.getByRole("button", { name: "web 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  wire.selected = { ...runFixture, state: "stopped", pid: null };
  act(() => wire.reply("runtime.stop", wire.selected));
  await userEvent.click(await screen.findByRole("button", { name: "되돌리기" }));
  await waitFor(() => expect(wire.requests("runtime.undo_stop")).toHaveLength(1));
  expect(wire.request("runtime.undo_stop").params).toEqual({
    runId: "run-1",
    attemptId: runFixture.attemptId,
    graphFingerprint: null,
  });
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
  act(() => wire.reject("runtime.undo_stop", "projects.trust_required"));
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  act(() => wire.reply("projects.trust_preview", trustPreview("p", { runDefinitions: [serviceDefinition.def] })));
  await userEvent.click(await screen.findByRole("button", { name: "명령 실행 승인" }));
  await waitFor(() => expect(wire.requests("projects.trust_approve")).toHaveLength(1));
  act(() => wire.reply("projects.trust_approve", { rev: "2" }));
  await waitFor(() => expect(wire.requests("runtime.undo_stop")).toHaveLength(2));
  act(() => wire.reply("runtime.undo_stop", runFixture));
  expect(await screen.findByText("web 다시 시작됨")).toBeVisible();
});
test("a service that undo cannot restart shows what to do next in its toast", async () => {
  const wire = new RunWire();
  show(wire);
  await press();
  await screen.findByText("PID 111");
  await userEvent.click(screen.getByRole("button", { name: "web 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  wire.selected = { ...runFixture, state: "stopped", pid: null };
  act(() => wire.reply("runtime.stop", wire.selected));
  await userEvent.click(await screen.findByRole("button", { name: "되돌리기" }));
  await waitFor(() => expect(wire.requests("runtime.undo_stop")).toHaveLength(1));
  act(() => wire.reject("runtime.undo_stop", "runtime.windows_copy_busy"));
  expect(await screen.findByText(/dotnet build-server shutdown/)).toBeVisible();
});
test("a service that undo failed to restart unexpectedly shows the diagnostic ID in its toast", async () => {
  const wire = new RunWire();
  show(wire);
  await press();
  await screen.findByText("PID 111");
  await userEvent.click(screen.getByRole("button", { name: "web 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  wire.selected = { ...runFixture, state: "stopped", pid: null };
  act(() => wire.reply("runtime.stop", wire.selected));
  await userEvent.click(await screen.findByRole("button", { name: "되돌리기" }));
  await waitFor(() => expect(wire.requests("runtime.undo_stop")).toHaveLength(1));
  act(() => wire.reject("runtime.undo_stop", "internal", "diag-5"));
  expect(await screen.findByText("진단 ID를 복사해 두면 원인을 찾을 수 있습니다. · 진단 diag-5")).toBeVisible();
});
test("container stop uses server undo only and restart never creates an undo", async () => {
  const wire = new RunWire();
  show(wire);
  await userEvent.click(await screen.findByRole("button", { name: "owned-container 재시작" }));
  await waitFor(() => expect(wire.requests("runtime.container_action")).toHaveLength(1));
  act(() => wire.reply("runtime.container_action", { id: wire.containers[0]!.id, action: "restart", undo: null }));
  await screen.findByText("owned-container 재시작됨");
  expect(screen.queryByRole("button", { name: "되돌리기" })).not.toBeInTheDocument();
  await waitFor(() => expect(screen.getByRole("button", { name: "owned-container 중지" })).toBeEnabled());
  await userEvent.click(screen.getByRole("button", { name: "owned-container 중지" }));
  await waitFor(() => expect(wire.requests("runtime.container_action")).toHaveLength(2));
  expect(wire.request("runtime.container_action", -1).params).toEqual({
    id: wire.containers[0]!.id,
    action: "stop",
    expect: { state: "running" },
  });
  const undo = { id: wire.containers[0]!.id, action: "start", expect: { state: "exited" } };
  act(() => wire.reply("runtime.container_action", { id: undo.id, action: "stop", undo }));
  await waitFor(() => expect(screen.getByRole("button", { name: "owned-container 재시작" })).toBeEnabled());
  await userEvent.click(screen.getByRole("button", { name: "되돌리기" }));
  await waitFor(() => expect(wire.requests("runtime.container_action")).toHaveLength(3));
  expect(wire.request("runtime.container_action", -1).params).toEqual(undo);
  act(() => wire.reply("runtime.container_action", { id: undo.id, action: "start", undo: null }));
});
test("Windows details expose target directory and notice without reporting wrapper CPU", async () => {
  const wire = new RunWire();
  wire.selected = {
    ...runFixture,
    windows: { directory: "C:\\dev\\owned", notice: "Windows에서 실행 · 자식 프로세스 종료는 보장하지 않음" },
  };
  show(wire);
  await press();
  expect(await screen.findByText(/실행 폴더: C:/)).toBeVisible();
  expect(screen.getByText("Windows 자원 측정 없음")).toBeVisible();
  expect(wire.requests("observe.processes")).toHaveLength(0);
  expect(screen.getByRole("button", { name: "포트 8123 브라우저로 열기" })).toBeVisible();
});

test("this PC only start ignores stale project trust without showing extra approval", async () => {
  const wire = new RunWire();
  wire.runs = [];
  wire.trust = "approval_required";
  show(wire);
  await userEvent.click(await screen.findByRole("button", { name: "web 시작" }));
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  act(() => wire.reply("runtime.start", runFixture));
  expect(await screen.findByText("PID 111")).toBeVisible();
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
  expect(screen.queryByText("실행 전 승인 필요")).not.toBeInTheDocument();
});
test("stop undo survives leaving the runs page and stopped containers cannot be stopped again", async () => {
  const wire = new RunWire();
  wire.containers[0]!.state = "exited";
  const view = show(wire);
  expect(await screen.findByRole("button", { name: "owned-container 중지" })).toBeDisabled();
  await userEvent.click(await screen.findByRole("button", { name: "web 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  act(() => wire.reply("runtime.stop", { ...runFixture, state: "stopped" }));
  await screen.findByRole("button", { name: "되돌리기" });
  view.rerender(
    <RpcProvider client={wire.client}>
      <RunStopUndo />
      <ToastHost />
    </RpcProvider>,
  );
  await userEvent.click(screen.getByRole("button", { name: "되돌리기" }));
  await waitFor(() => expect(wire.requests("runtime.undo_stop")).toHaveLength(1));
  expect(wire.request("runtime.undo_stop").params).toEqual({
    runId: "run-1",
    attemptId: runFixture.attemptId,
    graphFingerprint: null,
  });
  act(() => wire.reply("runtime.undo_stop", runFixture));
  expect(await screen.findByText("web 다시 시작됨")).toBeVisible();
});
test("the undo of a stopped personal service restarts that run and asks for no approval", async () => {
  useCurrentProject.setState({ id: undefined, unlinked: true });
  const wire = new RunWire();
  const mine: Run = { ...runFixture, id: "mine", projectId: null };
  wire.rows = [
    {
      owner: { kind: "personal" },
      group: "service",
      id: "web",
      definition: { state: "known", source: "thisPc", needsApproval: false },
      run: { run: mine },
      others: [],
      otherCount: 0,
    },
  ];
  show(wire);
  await userEvent.click(await screen.findByRole("button", { name: "web 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  act(() =>
    wire.reply("runtime.stop", { ...mine, state: "stopped", attemptId: "stopped", graphFingerprint: "checked" }),
  );
  await userEvent.click(await screen.findByRole("button", { name: "되돌리기" }));
  await waitFor(() => expect(wire.requests("runtime.undo_stop")).toHaveLength(1));
  expect(wire.request("runtime.undo_stop").params).toEqual({
    runId: "mine",
    attemptId: "stopped",
    graphFingerprint: "checked",
  });
  act(() => wire.reject("runtime.undo_stop", "runtime.state_changed"));
  expect(await screen.findByText(/목록에서 지금 상태와 명령/)).toBeVisible();
  expect(wire.requests("runtime.restart")).toHaveLength(0);
  await waitFor(() => expect(useToasts.getState().items.some((toast) => toast.tone === "danger")).toBe(true));
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
  expect(wire.requests("runtime.undo_stop")).toHaveLength(1);
});
test("정의 없는 살아 있는 서비스는 [로그]·[중지]만 보인다", async () => {
  const wire = new RunWire();
  const orphan: Run = { ...runFixture, id: "orphan-run", defId: "api", pid: 222 };
  wire.runs = [{ ...runFixture }, orphan];
  show(wire);
  const table = await screen.findByRole("table", { name: "정의 없는 실행 목록" });
  // A group of its own after 예약, at the same heading level as the others.
  expect(screen.getByRole("heading", { level: 3, name: "정의 없는 실행 1" })).toBeVisible();
  const labels = within(table)
    .getAllByRole("button")
    .map((button) => button.getAttribute("aria-label"));
  expect(labels).toEqual(["api 로그", "api 중지"]);
  for (const action of ["시작", "재시작", "수정"])
    expect(screen.queryByRole("button", { name: `api ${action}` })).not.toBeInTheDocument();
  const log = within(table).getByRole("button", { name: "api 로그" });
  expect(log).toHaveAttribute("aria-pressed", "false");
  wire.selected = orphan;
  await userEvent.click(log);
  expect(log).toHaveAttribute("aria-pressed", "true");
  await waitFor(() => expect(wire.request("runtime.get", -1).params).toEqual({ runId: "orphan-run" }));
  expect(await screen.findByRole("heading", { name: "api" })).toBeVisible();
  await userEvent.click(within(table).getByRole("button", { name: "api 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  expect(wire.request("runtime.stop").params).toEqual({ runId: "orphan-run" });
  wire.runs = [{ ...runFixture }];
  act(() => wire.reply("runtime.stop", { ...orphan, state: "stopped", pid: null }));
  expect(await screen.findByText("api 중지됨")).toBeVisible();
  // Without its definition the run cannot start again, so the stop has no undo.
  expect(screen.queryByRole("button", { name: "되돌리기" })).not.toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole("table", { name: "정의 없는 실행 목록" })).not.toBeInTheDocument());
});
test("정의 id가 같은 두 정의 없는 실행은 PID로 구분된다", async () => {
  const wire = new RunWire();
  // For example the same service in the main checkout and in a worktree.
  const main: Run = { ...runFixture, id: "orphan-main", defId: "api", pid: 222 };
  const worktree: Run = { ...runFixture, id: "orphan-worktree", defId: "api", pid: 333 };
  wire.runs = [{ ...runFixture }, main, worktree];
  show(wire);
  const table = await screen.findByRole("table", { name: "정의 없는 실행 목록" });
  const labels = within(table)
    .getAllByRole("button")
    .map((button) => button.getAttribute("aria-label"));
  expect(labels).toEqual(["api PID 222 로그", "api PID 222 중지", "api PID 333 로그", "api PID 333 중지"]);
  expect(within(table).getByText(/PID 333/)).toBeVisible();
  await userEvent.click(within(table).getByRole("button", { name: "api PID 333 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  expect(wire.request("runtime.stop").params).toEqual({ runId: "orphan-worktree" });
});

test("definition delete blocks live services, explains source/dependents/shadowing, and calls runtime.undefine", async () => {
  const wire = new RunWire();
  show(wire);
  await userEvent.click(await screen.findByRole("button", { name: "web 더 보기" }));
  expect(screen.getByRole("menuitem", { name: "삭제" })).toHaveAttribute("data-disabled");
  wire.runs = [];
  wire.defs = [
    { ...serviceDefinition, source: "projectFile" },
    {
      source: "thisPc",
      def: {
        kind: "task",
        id: "check",
        command: "pnpm check",
        cwd: ".",
        env: {},
        target: "linux",
        dependsOn: ["web"],
        worktree: null,
        secrets: [],
      },
    },
  ];
  wire.shadowed = [{ ...serviceDefinition, source: "thisPc" }];
  act(() => wire.changed("2"));
  await screen.findByRole("button", { name: "web 시작" });
  expect(screen.queryByRole("menuitem", { name: "삭제" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "web 더 보기" }));
  const del = await screen.findByRole("menuitem", { name: "삭제" });
  expect(del).not.toHaveAttribute("data-disabled");
  await userEvent.click(del);
  const dialog = await screen.findByRole("dialog", { name: "서비스 정의 삭제" });
  expect(dialog).toHaveTextContent(".devbox/devbox.toml");
  expect(dialog).toHaveTextContent("참조 중인 항목: check");
  expect(dialog).toHaveTextContent("가려져 있던 이 PC 정의가 다시 적용됩니다");
  expect(dialog).toHaveTextContent("기존 실행 로그와 이미 실행 중인 프로세스는 유지됩니다");
  await userEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
  await waitFor(() => expect(wire.requests("runtime.undefine")).toHaveLength(1));
  expect(wire.request("runtime.undefine").params).toEqual({ projectId: "p", id: "web", expected: wire.defs[0] });
  act(() => wire.reply("runtime.undefine", { rev: "3" }));
  expect(await screen.findByText("web 정의 삭제됨")).toBeVisible();
});

test("a rejected stale deletion refreshes the definitions and requires a new confirmation", async () => {
  const wire = new RunWire();
  wire.runs = [];
  wire.defs = [{ ...serviceDefinition, source: "projectFile" }];
  show(wire);
  await userEvent.click(await screen.findByRole("button", { name: "web 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "삭제" }));
  const dialog = await screen.findByRole("dialog", { name: "서비스 정의 삭제" });
  await userEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
  await waitFor(() => expect(wire.requests("runtime.undefine")).toHaveLength(1));
  wire.defs = [{ ...serviceDefinition, source: "thisPc" }];
  wire.rev = "3";
  act(() =>
    wire.deliver({
      type: "response",
      id: wire.request("runtime.undefine").id,
      error: { code: "runtime.definition_changed" },
    }),
  );
  expect(await screen.findByText(/실행 정의가 바뀌었습니다/)).toBeVisible();
  expect(wire.requests("runtime.undefine")).toHaveLength(1);
  await userEvent.click(await screen.findByRole("button", { name: "web 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "삭제" }));
  expect(await screen.findByRole("dialog")).toHaveTextContent("이 PC 저장소에서");
});

test("an unstarted definition's name is a text and keeps its primary start action", async () => {
  const wire = new RunWire();
  wire.runs = [];
  show(wire);
  expect(await screen.findByTitle("아직 실행하지 않았습니다")).toHaveTextContent("web");
  expect(screen.queryByRole("button", { name: "web 로그" })).toBeNull();
  expect(screen.getByRole("button", { name: "web 시작" })).toBeEnabled();
  expect(screen.queryByRole("button", { name: "web 중지" })).not.toBeInTheDocument();
});

const names = [
  { id: "a", name: "alpha", path: "/work/alpha", favorite: false, addedMs: 1 },
  { id: "b", name: "beta", path: "/work/beta", favorite: false, addedMs: 2 },
];
const known = { state: "known" as const, source: "projectFile" as const, needsApproval: false };
const rowOf = (project: string, id: string, run?: Partial<Run>, over: Partial<OverviewRow> = {}): OverviewRow => ({
  owner: { kind: "project", id: project },
  group: "service",
  id,
  definition: known,
  ...(run ? { run: { run: { ...runFixture, projectId: project, defId: id, ...run } } } : {}),
  others: [],
  otherCount: 0,
  ...over,
});
/** The list of every project, with these rows. */
function everything(rows: OverviewRow[]) {
  useCurrentProject.setState({ id: undefined, unlinked: false });
  const wire = new RunWire();
  wire.projects = names;
  wire.rows = rows;
  wire.containers = [];
  return wire;
}
const nameCell = (button: HTMLElement) => button.closest<HTMLElement>("[data-run-row]")!;

test("rows of one name in two projects are told apart, and a press goes to its own run", async () => {
  const wire = everything([rowOf("a", "web", { id: "aaaaaaaa-1111" }), rowOf("b", "web", { id: "bbbbbbbb-2222" })]);
  wire.rows![1]!.run!.folder = { kind: "project", path: "/work/beta/api" };
  show(wire);
  const beta = await screen.findByRole("button", { name: "web · beta 중지" });
  expect(screen.getByRole("button", { name: "web · alpha 중지" })).toBeVisible();
  const cell = nameCell(screen.getByRole("button", { name: "web · beta 로그" }));
  expect(cell).toHaveAttribute("data-run-row", "project:b/service/web");
  expect(cell).toHaveTextContent("/work/beta/api · 실행 bbbbbbbb");
  await userEvent.click(beta);
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  expect(wire.request("runtime.stop").params).toEqual({ runId: "bbbbbbbb-2222" });
});

test("two projects of one name are told apart by their folders", async () => {
  const wire = everything([rowOf("a", "web", { id: "run-a" }), rowOf("b", "web", { id: "run-b" })]);
  wire.projects = [names[0]!, { ...names[1]!, name: "alpha" }];
  show(wire);
  expect(await screen.findByRole("button", { name: "web · alpha(/work/alpha) 로그" })).toBeVisible();
  expect(screen.getByRole("button", { name: "web · alpha(/work/beta) 로그" })).toBeVisible();
});

test.each([
  [{ kind: "project", path: "/home/me/work/alpha/api" }, "~/work/alpha/api"],
  [{ kind: "agent", id: "t1" }, "에이전트 작업 ‘로그인 고치기’"],
  [{ kind: "agent", id: "closed-long-ago" }, "에이전트 작업 폴더"],
  [{ kind: "outside" }, "프로젝트 밖 폴더"],
  [undefined, undefined],
] as const)("the folder %o reads as %s", (folder, text) => {
  const tasks = [{ id: "t1", title: "로그인 고치기" }] as AgentTask[];
  expect(runPlace(folder, tasks, "/home/me")).toBe(text);
});

test.each([
  ["every project", undefined, "alpha · "],
  ["that project", "a", ""],
])("the second line in %s", async (_, scope, owner) => {
  const wire = everything([
    rowOf("a", "web", { restarts: 2 }),
    rowOf(
      "a",
      "check",
      { id: "run-2", kind: "task", state: "exited", exit: { code: 0 } as Run["exit"] },
      {
        group: "task",
        definition: { ...known, source: "thisPc" },
      },
    ),
  ]);
  wire.ports = [3001, 3000].map((port) => ({ port, runId: "run-1" }));
  useCurrentProject.setState({ id: scope });
  show(wire);
  expect(
    await screen.findByText(`${owner}프로젝트 파일 · 실행 중 · 준비됨 · 포트 3000, 3001 · 재시작 2회`),
  ).toBeVisible();
  expect(screen.getByText(`${owner}이 PC · 완료 · 종료 코드 0 · 재시작 0회`)).toBeVisible();
});

test("more than three ports are counted, and a Windows run says its own once it is ready", async () => {
  const wire = everything([
    rowOf("a", "web"),
    rowOf("a", "api", { id: "run-1", ready: false }),
    rowOf("a", "win", { id: "run-9", windows: { directory: "", notice: "" }, port: 7000 }),
  ]);
  wire.ports = [5, 4, 3, 2, 1].map((port) => ({ port, runId: "run-1" }));
  show(wire);
  expect(await screen.findByText(/실행 중 · 준비 중 · 포트 1, 2, 3 외 2개/)).toBeVisible();
  expect(screen.getByText(/실행 중 · 준비됨 · 포트 7000/)).toBeVisible();
  expect(screen.getByText("alpha · 프로젝트 파일 · 실행 기록 없음 · 재시작 0회")).toBeVisible();
});

test("a schedule says whether its project could be read, and opens the run of its last start", async () => {
  const plan = (project: string): OverviewRow =>
    rowOf(project, `nightly-${project}`, undefined, {
      group: "schedule",
      definition: { ...known, source: "thisPc" },
      schedule: {
        task: "build",
        cron: "0 3 * * *",
        nextMs: new Date(2026, 11, 25, 9, 0).getTime(),
        last: { atMs: 1, result: "succeeded", runId: "run-7" },
      },
    });
  const wire = everything([plan("a"), plan("b"), plan("c"), plan("d")]);
  wire.unavailable = [
    { owner: { kind: "project", id: "b" }, reason: { kind: "config" } },
    { owner: { kind: "project", id: "c" }, reason: { kind: "timeout" } },
  ];
  // An expression without a next time.
  delete wire.rows![3]!.schedule!.nextMs;
  delete wire.rows![3]!.schedule!.last;
  show(wire);
  expect(await screen.findByText("alpha · 이 PC · 작업 build · 다음 12월 25일 09:00 · 최근 성공")).toBeVisible();
  expect(
    screen.getByText("beta · 이 PC · 작업 build · 최근 성공 · 프로젝트를 읽지 못해 예약을 실행하지 않습니다."),
  ).toBeVisible();
  expect(
    screen.getByText(
      "c · 이 PC · 작업 build · 최근 성공 · 프로젝트 폴더가 답하지 않아 다음 실행을 확인하지 못했습니다.",
    ),
  ).toBeVisible();
  expect(screen.getByText("d · 이 PC · 작업 build · 다음 없음 · 최근 없음")).toBeVisible();
  // A line that gives no next time has no tooltip with one.
  expect(screen.getByText(/^alpha · .*다음 12월 25일/)).toHaveAttribute("title");
  expect(screen.getByText(/^beta · /)).not.toHaveAttribute("title");
  expect(screen.getByText(/^c · /)).not.toHaveAttribute("title");
  expect(screen.getByRole("button", { name: "nightly-a 로그" })).toBeVisible();
  expect(screen.queryByRole("button", { name: "nightly-d 로그" })).toBeNull();
});

test("the other live runs of a definition open below its row, each with its own stop", async () => {
  const other = (id: string) => ({ run: { ...runFixture, id, projectId: "a" } });
  const wire = everything([
    rowOf("a", "web", { id: "run-1" }, { others: [other("second-1"), other("third-22")], otherCount: 25 }),
  ]);
  show(wire);
  const more = await screen.findByRole("button", { name: "실행 중 25개 더" });
  expect(more).toHaveAttribute("aria-expanded", "false");
  await userEvent.click(more);
  expect(more).toHaveAttribute("aria-expanded", "true");
  expect(screen.getByText("나머지는 실행 칸의 [지난 실행]에서 볼 수 있습니다.")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "web 실행 third-22 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  expect(wire.request("runtime.stop").params).toEqual({ runId: "third-22" });
  expect(screen.getByRole("button", { name: "web 중지" })).toBeVisible();
});

test("a run of an unreadable project has its log and stop, and says so", async () => {
  const wire = everything([rowOf("a", "web", {}, { definition: { state: "unknown" } })]);
  show(wire);
  const log = await screen.findByRole("button", { name: "web 로그" });
  expect(nameCell(log)).toHaveAttribute("data-run-row", "run/run-1");
  expect(screen.getByText("alpha · 정의 확인 불가 · 실행 중 · 준비됨 · 포트 8123 · 재시작 0회")).toBeVisible();
  expect(screen.queryByRole("button", { name: "web 더 보기" })).toBeNull();
  expect(screen.getByRole("button", { name: "web 중지" })).toBeEnabled();
});

test("one changed run among 600 rows draws one row again", async () => {
  const rows = Array.from({ length: 600 }, (_, index) =>
    rowOf("a", `service-${index}`, { id: `run-${index}`, defId: `service-${index}` }),
  );
  const wire = everything(rows);
  show(wire);
  // Avoid computing the accessible names of every button in this render-count test.
  await waitFor(() => expect(document.querySelector('button[aria-label="service-599 로그"]')).toBeInTheDocument(), {
    timeout: 30_000,
  });
  await waitFor(() => expect(screen.getAllByText(/^alpha · /)).toHaveLength(600));
  // The ports and project names have arrived.
  await screen.findByText(/포트 8123/);
  drawn.count = 0;
  // A change of the agent tasks draws no closed row.
  await act(async () => wire.reply("agents.list", { rev: "2", items: [task("t1", "running")] }));
  wire.rows = rows.map((row, index) =>
    index === 300 ? { ...row, run: { run: { ...row.run!.run, restarts: 4 } } } : row,
  );
  wire.readMs = 2;
  act(() => wire.changed("2"));
  await screen.findByText(/재시작 4회/, undefined, { timeout: 10_000 });
  expect(drawn.count).toBe(1);
}, 60_000);

test.each([
  ["stopped", "중지됨"],
  ["skippedMissed", "지난 예약 건너뜀"],
  ["skippedTrust", "승인 필요로 건너뜀"],
] as const)("the dot of a schedule whose last start was %s says %s", async (result, label) => {
  const wire = everything([
    rowOf("a", "nightly", undefined, {
      group: "schedule",
      schedule: { task: "build", cron: "0 3 * * *", last: { atMs: 1, result } },
    }),
  ]);
  show(wire);
  const rows = within(await screen.findByRole("region", { name: "예약" }));
  expect(rows.getByRole("img", { name: label })).toBeInTheDocument();
});
