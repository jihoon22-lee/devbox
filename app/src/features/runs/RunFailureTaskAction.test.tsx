import { act, cleanup, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import type { LogLine, Run } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { activePane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useDrafts } from "../agents/detail/drafts";
import { NewTaskDialog } from "../agents/NewTaskDialog";
import { useStartDraft } from "../agents/start/startDraft";
import { profiles, task } from "../agents/test-fixtures";
import { type AgentDraft, useAgentsUi } from "../agents/ui";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { RunsRoute } from "./RunsRoute";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

vi.mock("../terminal/TerminalView", () => import("../agents/detail/test-terminal"));

// Like Shell, wrap both the runs list and the agent pane opened by the handoff.
const around = (tree: ReactNode) => <ProjectDataProvider>{tree}</ProjectDataProvider>;

const failed = (id: string, startedMs: number, code: number): Run => ({
  ...runFixture,
  id,
  state: "exited",
  exit: { attemptId: `attempt-${id}`, code, endedMs: startedMs + 500, by: "wrapper" },
  startedMs,
  endedMs: startedMs + 500,
  ready: false,
  pid: null,
});
const row = (text: string, runId: string): LogLine => ({
  text,
  src: { kind: "run", runId },
  ts: "1",
  stream: "stderr",
});
/** The new task form as the app mounts it once for every section (AgentCommands). */
function TaskForm() {
  const { creating, setCreating } = useAgentsUi();
  return <NewTaskDialog open={creating} onOpenChange={setCreating} onCreated={() => {}} />;
}
function show(wire: RunWire, run: Run) {
  wire.runs = [run];
  wire.selected = run;
  renderSection(
    <>
      <RunsRoute />
      <TaskForm />
    </>,
    { client: wire.client, around },
  );
}
/** Opens the run's pane from its row, once. */
const fixButton = async () => {
  if (!screen.queryByRole("tabpanel")) await userEvent.click(await screen.findByRole("button", { name: "web 로그" }));
  return screen.findByRole("button", { name: "에이전트로 고치기" });
};
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: "p", unlinked: false });
});
afterEach(() => {
  cleanup();
  resetWorkbench();
  useAgentsUi.getState().setCreating(false);
  useStartDraft.getState().clear();
  useCurrentProject.getState().set(undefined);
});

const mine: Run = { ...failed("mine", 2_000, 1), projectId: null, defId: "backup" };

test("a failed personal run fills a draft in the folder it ran in, with no project", async () => {
  const wire = new RunWire();
  wire.cwd = "/home/me/tools";
  show(wire, mine);
  act(() => void openTarget({ kind: "run", id: "mine" }));
  await userEvent.click(await screen.findByRole("button", { name: "에이전트로 고치기" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  await act(async () => wire.reply("logs.search", { items: [row("disk full", "mine")], nextCursor: null }));
  expect(await screen.findByRole("radio", { name: "폴더 선택" })).toBeChecked();
  const { draft } = useAgentsUi.getState();
  expect(draft).toEqual({
    title: "Fix failed run backup",
    kind: "directory",
    path: "/home/me/tools",
    projectId: null,
    prompt: expect.stringContaining("> disk full"),
  });
  // The project on screen is not the run's.
  expect(useCurrentProject.getState().id).toBe("p");
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("a failed personal run without a known folder is only added to open tasks of no project", async () => {
  useDrafts.setState({ text: {} });
  const wire = new RunWire();
  show(wire, mine);
  act(() => void openTarget({ kind: "run", id: "mine" }));
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const free = { projectId: null, location: "directory" } as const;
  await act(async () =>
    wire.reply("agents.list", {
      rev: "1",
      items: [
        { ...task("a-free", "running"), ...free, title: "폴더 작업" },
        { ...task("a-closed", "closed"), ...free, title: "닫힌 작업" },
        { ...task("a-project", "running"), projectId: "p", title: "프로젝트 작업" },
        // In a folder of its own, but linked to a project.
        { ...task("a-linked", "running"), projectId: "p", location: "directory", title: "연결한 작업" },
      ],
    }),
  );
  await userEvent.click(await screen.findByRole("button", { name: "진행 중 작업에 초안 붙이기 ▾" }));
  expect(screen.getAllByRole("menuitem").map((item) => item.textContent)).toEqual(["폴더 작업"]);
  await userEvent.click(screen.getByRole("menuitem", { name: "폴더 작업" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  await act(async () => wire.reply("logs.search", { items: [row("disk full", "mine")], nextCursor: null }));
  await waitFor(() => expect(useDrafts.getState().text["a-free"]).toContain("> disk full"));
  expect(await screen.findByRole("textbox", { name: "에이전트에게 보낼 지시" })).toHaveValue(
    useDrafts.getState().text["a-free"],
  );
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "a-free" });
  expect(wire.requests("agents.send")).toHaveLength(0);
  expect(screen.queryByRole("button", { name: "에이전트로 고치기" })).toBeNull();
});

test("failed_run_handoff_drops_late_logs_after_target_change", async () => {
  const wire = new RunWire();
  const a = failed("run-a", 2_000, 1);
  const b = failed("run-b", 1_000, 2);
  wire.history = [a, b];
  const drafts: AgentDraft[] = [];
  const stop = useAgentsUi.subscribe((state, previous) => {
    if (state.draft && state.draft !== previous.draft) drafts.push(state.draft);
  });
  show(wire, a);
  await userEvent.click(await fixButton());
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  const forA = wire.request("logs.search");
  expect(forA.params).toMatchObject({ sources: [{ kind: "run", runId: "run-a" }] });
  expect(await fixButton()).toBeDisabled();
  // Run B is shown while A's logs are still on their way.
  wire.selected = b;
  await userEvent.selectOptions(screen.getByRole("combobox", { name: "지난 실행" }), "run-b");
  expect(await screen.findByText("run-b")).toBeVisible();
  expect(wire.sent).toContainEqual({ type: "cancel", id: forA.id });
  // A cancel only asks the daemon to stop, so A's reply can still come and complete the read.
  await act(async () =>
    wire.deliver({ type: "response", id: forA.id, result: { items: [row("A의 오류", "run-a")], nextCursor: null } }),
  );
  expect(useAgentsUi.getState().draft).toBeUndefined();
  await userEvent.click(await fixButton());
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(2));
  const forB = wire.request("logs.search", 1);
  expect(forB.params).toMatchObject({ sources: [{ kind: "run", runId: "run-b" }] });
  await act(async () =>
    wire.deliver({ type: "response", id: forB.id, result: { items: [row("B의 오류", "run-b")], nextCursor: null } }),
  );
  await waitFor(() => expect(drafts).toHaveLength(1));
  expect(drafts[0]?.prompt).toContain("실행 ID run-b");
  expect(drafts[0]?.prompt).toContain("> B의 오류");
  expect(drafts.some((draft) => draft.prompt.includes("A의 오류") || draft.prompt.includes("run-a"))).toBe(false);
  stop();
});

test("failed_run_draft_has_summary_and_log_tail_within_the_create_limit", async () => {
  const wire = new RunWire();
  show(wire, failed("run-1", 2_000, 1));
  await userEvent.click(await fixButton());
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  // Newest first, as the daemon pages them: 200 rows of about 1.2 KB, far beyond the 64 KiB create limit.
  const items = Array.from({ length: 200 }, (_, i) =>
    row(`${i === 0 ? "가장 새 줄" : i === 199 ? "가장 오래된 줄" : `줄 ${i}`} ${"한".repeat(400)}`, "run-1"),
  );
  await act(async () => wire.reply("logs.search", { items, nextCursor: null }));
  await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(1));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", {
      rev: "1",
      items: [{ id: "p", name: "웹 프로젝트", path: "/fixture/p", favorite: false, addedMs: 1 }],
    });
    wire.reply("agents.profiles", { items: profiles });
  });
  const prompt = (screen.getByLabelText("지시문") as HTMLTextAreaElement).value;
  expect(prompt.split("\n").slice(0, 2)).toEqual([
    "실행 web이(가) 실패했습니다(종료 코드 1, 실행 ID run-1). 아래 가려진 실행 로그 끝을 보고 원인을 고쳐 주세요.",
    "> [전송 크기 제한으로 일부 로그 생략]",
  ]);
  // The tail is what gets cut: the newest row ends the prompt and the oldest is gone.
  expect(prompt.trimEnd().split("\n").at(-1)).toMatch(/^> 가장 새 줄 한/);
  expect(prompt).not.toContain("가장 오래된 줄");
  expect(new TextEncoder().encode(prompt).length).toBeLessThanOrEqual(65536);
  // The page lists the definition with its command; none of it reaches the prompt.
  const { def } = serviceDefinition;
  if (def.kind !== "service") throw new Error("the fixture definition is a service");
  expect(prompt).not.toContain(def.command);
  expect(screen.getByLabelText("제목")).toHaveValue("Fix failed run web");
  await waitFor(() => expect(screen.getByRole("combobox", { name: "프로젝트" })).toHaveTextContent("웹 프로젝트"));
  expect(useAgentsUi.getState().draft).toEqual({
    title: "Fix failed run web",
    kind: "worktree",
    projectId: "p",
    prompt,
  });
  expect(screen.getByRole("radio", { name: "작업 폴더" })).toBeChecked();
  // The note-length notice belongs to notes; the quote carries its own omission line.
  expect(screen.queryByText(/노트 내용이 길어/)).toBeNull();
  expect(wire.requests("agents.start")).toHaveLength(0);
});

test("failed_run_log_read_failure_shows_the_reason_and_opens_nothing", async () => {
  const wire = new RunWire();
  show(wire, failed("run-1", 2_000, 1));
  const fix = await fixButton();
  await userEvent.click(fix);
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("logs.search").id,
      error: { code: "internal" },
      diagnosticId: "diag-7",
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent(messageText("internal", undefined, "diag-7"));
  expect(fix).toBeEnabled();
  expect(useAgentsUi.getState().creating).toBe(false);
});

test.each([
  ["the daemon answers the cancel sent at the limit", "call"],
  ["the limit trips between pages", "page"],
] as const)("failed_run_log_read_timeout_is_reported_as_a_timeout: %s", async (_case, where) => {
  const wire = new RunWire();
  show(wire, failed("run-1", 2_000, 1));
  const fix = await fixButton();
  // The read's own bound has already run out when the next page is due.
  if (where === "page")
    vi.spyOn(AbortSignal, "timeout").mockReturnValue(
      AbortSignal.abort(new DOMException("signal timed out", "TimeoutError")),
    );
  await userEvent.click(fix);
  if (where === "call") {
    await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
    await act(async () =>
      wire.deliver({ type: "response", id: wire.request("logs.search").id, error: { code: "cancelled" } }),
    );
  }
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "실행 로그를 제한 시간 안에 읽지 못했습니다. 다시 시도해 주세요.",
  );
  expect(fix).toBeEnabled();
  expect(useAgentsUi.getState().creating).toBe(false);
});

test("failed run appends masked log draft to an existing open agent task without auto-sending", async () => {
  useDrafts.setState({ text: {} });
  const wire = new RunWire();
  const run = failed("run-9", 2_000, 1);
  wire.runs = [run];
  wire.selected = run;
  const { router } = renderSection(<RunsRoute />, { client: wire.client, around });
  await userEvent.click(await screen.findByRole("button", { name: "web 로그" }));
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.list", {
      rev: "1",
      items: [
        { ...task("a-open", "running"), projectId: "p", title: "열린 작업" },
        { ...task("a-closed", "closed"), projectId: "p", title: "닫힌 작업" },
        { ...task("a-other", "running"), projectId: "other", title: "다른 프로젝트" },
        // Only linked to the project: the run's log is not this task's to fix.
        { ...task("a-linked", "running"), projectId: "p", location: "directory", title: "연결만 한 작업" },
      ],
    }),
  );
  await userEvent.click(await screen.findByRole("button", { name: "진행 중 작업에 초안 붙이기 ▾" }));
  expect(screen.queryByRole("menuitem", { name: "닫힌 작업" })).toBeNull();
  expect(screen.queryByRole("menuitem", { name: "다른 프로젝트" })).toBeNull();
  expect(screen.queryByRole("menuitem", { name: "연결만 한 작업" })).toBeNull();
  await userEvent.click(await screen.findByRole("menuitem", { name: "열린 작업" }));
  await waitFor(() => expect(wire.requests("logs.search")).toHaveLength(1));
  await act(async () => wire.reply("logs.search", { items: [row("failure detail", "run-9")], nextCursor: null }));
  await waitFor(() => expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "a-open" }));
  // The list stays: only the body shows the task.
  expect(router.state.location.pathname).toBe("/runs");
  expect(useDrafts.getState().text["a-open"]).toContain("실행 ID run-9");
  expect(useDrafts.getState().text["a-open"]).toContain("> failure detail");
  expect(await screen.findByRole("textbox", { name: "에이전트에게 보낼 지시" })).toHaveValue(
    useDrafts.getState().text["a-open"],
  );
  expect(wire.requests("agents.send")).toHaveLength(0);
});
