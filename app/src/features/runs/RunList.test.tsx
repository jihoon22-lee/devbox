import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ErrorCode } from "../../rpc/client";
import type { Run } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useToasts } from "../../ui";
import { ToastHost } from "../../ui/Toast";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { trustPreview } from "../projects/trust-fixtures";
import { RunStopUndo } from "./RunStopUndo";
import { RunsRoute } from "./RunsRoute";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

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
  await waitFor(() => expect(wire.requests("runtime.restart")).toHaveLength(1));
  expect(wire.request("runtime.restart").params).toEqual({ runId: "run-1" });
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
  act(() => wire.reject("runtime.restart", "projects.trust_required"));
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  act(() => wire.reply("projects.trust_preview", trustPreview("p", { runDefinitions: [serviceDefinition.def] })));
  await userEvent.click(await screen.findByRole("button", { name: "명령 실행 승인" }));
  await waitFor(() => expect(wire.requests("projects.trust_approve")).toHaveLength(1));
  act(() => wire.reply("projects.trust_approve", { rev: "2" }));
  await waitFor(() => expect(wire.requests("runtime.restart")).toHaveLength(2));
  act(() => wire.reply("runtime.restart", runFixture));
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
  await waitFor(() => expect(wire.requests("runtime.restart")).toHaveLength(1));
  act(() => wire.reject("runtime.restart", "runtime.windows_copy_busy"));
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
  await waitFor(() => expect(wire.requests("runtime.restart")).toHaveLength(1));
  act(() => wire.reject("runtime.restart", "internal", "diag-5"));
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
  await waitFor(() => expect(wire.requests("runtime.restart")).toHaveLength(1));
  expect(wire.request("runtime.restart").params).toEqual({ runId: "run-1" });
  act(() => wire.reply("runtime.restart", runFixture));
  expect(await screen.findByText("web 다시 시작됨")).toBeVisible();
});
test("정의 없는 살아 있는 서비스는 [로그]·[중지]만 보인다", async () => {
  const wire = new RunWire();
  const orphan: Run = { ...runFixture, id: "orphan-run", defId: "api", pid: 222 };
  wire.runs = [{ ...runFixture }, orphan];
  show(wire);
  const table = await screen.findByRole("table", { name: "정의 없는 실행 목록" });
  // A sub-group of 서비스, one heading level below it.
  expect(screen.getByRole("heading", { level: 4, name: "정의 없는 실행 1" })).toBeVisible();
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
  const del = await screen.findByRole("menuitem", { name: "삭제" });
  await waitFor(() => expect(del).not.toHaveAttribute("data-disabled"));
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
  expect(await screen.findByText(/삭제하려던 실행 정의가 바뀌었습니다/)).toBeVisible();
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
