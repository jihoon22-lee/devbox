import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useEffect } from "react";
import type { Definition, Run } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";
import { activePane, targetsIn } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { NotificationCenter } from "../notifications/NotificationCenter";
import { subscribeNativeNavigation } from "../notifications/native";
import { useNotifications } from "../notifications/store";
import { useCurrentProject } from "../projects/store";
import { projects } from "../projects/test-wire";
import { RunsRoute } from "./RunsRoute";
import { useExpandedRows, useRunFilters } from "./runFilterStore";
import { revealRun, useRunReveal } from "./runReveal";
import { useSystemView } from "./systemView";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "main" }) }));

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
const tabs = () => useWorkbench.getState().layout.tabs;
const panes = () => tabs().flatMap((tab) => targetsIn(tab.root));
const shown = () => activePane(useWorkbench.getState().layout);
const list = () => within(screen.getByRole("complementary", { name: "목록" }));
const pane = () => within(screen.getByRole("tabpanel"));
const row = (name: string) => list().findByRole("button", { name: `${name} 로그` });

test("a project switch changes the list alone: the pane keeps its head, its log and one subscription", async () => {
  const wire = new RunWire();
  await show(wire);
  await userEvent.click(await row("web"));
  expect(await pane().findByText("PID 111")).toBeVisible();
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  act(() => useCurrentProject.getState().set("q"));
  await waitFor(() =>
    expect(wire.request("runtime.overview", -1).params).toMatchObject({ scope: { kind: "project", id: "q" } }),
  );
  expect(pane().getByRole("heading", { name: "web" })).toBeVisible();
  expect(pane().getByText("PID 111")).toBeVisible();
  expect(pane().getByRole("region", { name: "실행 로그" })).toBeVisible();
  expect(wire.requests("logs.open")).toHaveLength(1);
});

test("three rows pressed in turn share one preview tab and the list keeps the focus", async () => {
  await show(threeRuns());
  for (const name of ["web", "api", "db"]) await userEvent.click(await row(name));
  expect(tabs()).toEqual([expect.objectContaining({ preview: true })]);
  expect(shown()).toEqual({ kind: "run", id: "run-3" });
  expect(await row("db")).toHaveFocus();
  expect(await row("db")).toHaveAttribute("aria-pressed", "true");
  expect(await row("web")).toHaveAttribute("aria-pressed", "false");
});

test("the menu of a row opens it beside the shown pane", async () => {
  await show(threeRuns());
  await userEvent.click(await row("web"));
  await userEvent.click(list().getByRole("button", { name: "api 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "현재 칸 오른쪽으로" }));
  expect(tabs()).toHaveLength(1);
  expect(panes()).toEqual([
    { kind: "run", id: "run-1" },
    { kind: "run", id: "run-2" },
  ]);
});

test("a definition that never ran has no button for a log", async () => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  expect(await list().findByTitle("아직 실행하지 않았습니다")).toHaveTextContent("web");
  expect(list().queryByRole("button", { name: "web 로그" })).toBeNull();
  expect(panes()).toEqual([]);
});

test("a late start answer opens behind the pane the user went to", async () => {
  const wire = threeRuns();
  wire.runs = wire.runs.slice(1);
  await show(wire);
  await userEvent.click(await row("api"));
  act(() => void openTarget({ kind: "run", id: "run-3" }, { place: "right" }));
  await userEvent.click(list().getByRole("button", { name: "web 시작" }));
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  await userEvent.click(document.querySelector<HTMLElement>('[data-pane-target="run:run-2"]')!);
  expect(shown()).toEqual({ kind: "run", id: "run-2" });
  await act(async () => wire.reply("runtime.start", runOf("web", "run-9")));
  expect(tabs()).toHaveLength(2);
  expect(shown()).toEqual({ kind: "run", id: "run-2" });
  expect(tabs()[1]!.preview).toBeFalsy();
});

test("a start the user waited for opens in a preview tab, and the focus stays", async () => {
  const wire = new RunWire();
  wire.runs = [];
  await show(wire);
  const start = await list().findByRole("button", { name: "web 시작" });
  await userEvent.click(start);
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  await act(async () => wire.reply("runtime.start", runOf("web", "run-9")));
  expect(tabs()).toEqual([expect.objectContaining({ preview: true })]);
  expect(shown()).toEqual({ kind: "run", id: "run-9" });
  expect(document.querySelector('[data-pane-target="run:run-9"]')).not.toContainElement(
    document.activeElement as HTMLElement,
  );
});

test.each(["시작", "재시작"])("%s puts the new run into the pane of the earlier one, wherever it is", async (name) => {
  const wire = threeRuns();
  if (name === "시작") wire.runs[0] = runOf("web", "run-1", { state: "exited", pid: null });
  await show(wire);
  await userEvent.click(await row("web"));
  act(() => void openTarget({ kind: "run", id: "run-2" }));
  if (name === "시작") await userEvent.click(list().getByRole("button", { name: "web 시작" }));
  else {
    await userEvent.click(list().getByRole("button", { name: "web 더 보기" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "재시작" }));
  }
  const method = name === "시작" ? "runtime.start" : "runtime.restart";
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  // The list shows the new run before the answer arrives; the earlier one was read at the click.
  wire.runs = [runOf("web", "run-9"), ...wire.runs.slice(1)];
  await act(async () => wire.changed("2"));
  await act(async () => wire.reply(method, runOf("web", "run-9")));
  expect(panes()).toEqual([
    { kind: "run", id: "run-9" },
    { kind: "run", id: "run-2" },
  ]);
  expect(shown()).toEqual({ kind: "run", id: "run-2" });
});

test("stopping a run leaves the panes as they are", async () => {
  const wire = new RunWire();
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "web 중지" }));
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  await act(async () => wire.reply("runtime.stop", { ...runFixture, state: "stopped" }));
  expect(panes()).toEqual([]);
});

test.each(["no definition", "no project", "disconnected"])("the list and [시스템 상태] show with %s", async (kind) => {
  const wire = new RunWire();
  wire.defs = [];
  wire.runs = [];
  if (kind === "no project") useCurrentProject.getState().set(undefined);
  await show(wire);
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  if (kind === "disconnected") await act(async () => wire.close());
  expect(list().getByRole("heading", { name: "실행" })).toBeVisible();
  expect(list().getByRole("button", { name: "시스템 상태" })).toBeEnabled();
  if (kind === "no definition") expect(await list().findByText("등록된 서비스 없음")).toBeVisible();
  if (kind === "no project") {
    await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
    await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
    // Everything is listed when no project is chosen.
    expect(await list().findByRole("button", { name: "owned-container 로그" })).toBeVisible();
    expect(list().queryByText("프로젝트를 선택하세요")).toBeNull();
    expect(list().queryByRole("button", { name: "프로젝트 추가" })).toBeNull();
  }
});

test("without any registered project the list offers to add one", async () => {
  useCurrentProject.getState().set(undefined);
  const wire = new RunWire();
  await show(wire);
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items: [] }));
  expect(await list().findByRole("button", { name: "프로젝트 추가" })).toBeVisible();
});

test("[시스템 상태] opens the pane, whose four views keep their order and are remembered", async () => {
  const wire = new RunWire();
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "시스템 상태" }));
  expect(shown()).toEqual({ kind: "page", name: "system" });
  const labels = ["포트 목록", "프로세스 목록", "사용자 서비스", "WSL 리소스"];
  await screen.findByRole("navigation", { name: "시스템 상태" });
  const nav = () => within(screen.getByRole("navigation", { name: "시스템 상태" }));
  expect(
    nav()
      .getAllByRole("button")
      .map((item) => item.textContent),
  ).toEqual(labels);
  expect(nav().getByRole("button", { current: "page" })).toHaveTextContent("포트 목록");
  await userEvent.click(nav().getByRole("button", { name: "프로세스 목록" }));
  expect(await screen.findByRole("heading", { name: "프로세스 목록" })).toBeVisible();
  await waitFor(() => expect(wire.requests("observe.processes").length).toBeGreaterThan(0));
  expect(wire.request("observe.processes", -1).params).toEqual({ projectId: "p" });
  await userEvent.click(nav().getByRole("button", { name: "사용자 서비스" }));
  await waitFor(() => expect(wire.requests("observe.units").length).toBeGreaterThan(0));
  // Hidden and shown again: the view stays.
  act(() => void openTarget({ kind: "run", id: "run-1" }));
  await userEvent.click(list().getByRole("button", { name: "시스템 상태" }));
  expect(nav().getByRole("button", { current: "page" })).toHaveTextContent("사용자 서비스");
});

test("saving a definition reads the auto-detected suggestions again", async () => {
  const wire = new RunWire();
  wire.suggestions = [{ id: "build", command: "pnpm build", kind: "task", from: "package.json" }];
  await show(wire);
  await userEvent.click(await screen.findByRole("button", { name: "작업 추가 ▾" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "자동 감지 제안" }));
  await userEvent.click(await screen.findByRole("button", { name: "명령 확인 후 추가" }));
  await waitFor(() => expect(wire.requests("runtime.detect")).toHaveLength(1));
  await userEvent.click(await screen.findByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  await act(async () =>
    wire.reply("runtime.define", {
      rev: "2",
      definition: { source: "projectFile", def: { ...serviceDefinition.def, id: "build" } },
    }),
  );
  await waitFor(() => expect(wire.requests("runtime.detect")).toHaveLength(2));
});

test("an address that names a project alone changes the scope and leaves no entry", async () => {
  useCurrentProject.getState().set("other");
  const { router } = await show(new RunWire(), "/runs?projectId=p");
  await waitFor(() => expect(useCurrentProject.getState().id).toBe("p"));
  await waitFor(() => expect(router.state.location.search).not.toHaveProperty("projectId"));
  expect(router.history.length).toBe(1);
  await act(() => router.navigate({ to: "/notes" }));
  await act(() => router.navigate({ to: "/runs", search: { projectId: "p" } }));
  act(() => useCurrentProject.getState().set("q"));
  await act(async () => router.history.back());
  await waitFor(() => expect(router.state.location.pathname).toBe("/notes"));
  expect(useCurrentProject.getState().id).toBe("q");
});

test("an address that names a task shows its row and opens its latest run without taking the focus", async () => {
  useCurrentProject.getState().set("other");
  const wire = threeRuns();
  await show(wire, "/runs?projectId=p&task=api");
  const api = await row("api");
  await waitFor(() => expect(api).toHaveAttribute("aria-current", "true"));
  expect(useCurrentProject.getState().id).toBe("p");
  await waitFor(() => expect(shown()).toEqual({ kind: "run", id: "run-2" }));
  expect(document.querySelector('[data-pane-target="run:run-2"]')).not.toContainElement(
    document.activeElement as HTMLElement,
  );
  expect(useRunReveal.getState().target).toBeUndefined();
});

test("an address with a run ignores the task and keeps the scope", async () => {
  useCurrentProject.getState().set("other");
  const wire = threeRuns();
  await show(wire, "/runs?projectId=p&task=api&runId=run-3");
  await waitFor(() => expect(shown()).toEqual({ kind: "run", id: "run-3" }));
  expect(useCurrentProject.getState().id).toBe("other");
  expect(useRunReveal.getState().target).toBeUndefined();
});

test("a notice from the bell and one from the host open the pane of their run", async () => {
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  useCurrentProject.getState().set("other");
  const wire = new RunWire();
  wire.records = { "historical-run": { ...runFixture, id: "historical-run", defId: "검사/test", pid: 987 } };
  let deliver!: (event: { payload: unknown }) => void;
  mocks.listen.mockImplementation(async (name, callback) => {
    if (name === "devbox://navigate") deliver = callback;
    return vi.fn();
  });
  mocks.invoke.mockResolvedValue(null);
  useNotifications.getState().pushOnce({
    key: "run:e1",
    kind: "run",
    title: "예약 실행 실패",
    body: "검사/test",
    target: { to: "/runs", search: { projectId: "p", runId: "historical-run", task: "scheduled/parent" } },
  });
  let router!: ReturnType<typeof renderSection>["router"];
  function Host() {
    useEffect(() => subscribeNativeNavigation((target) => router.navigate(target)), []);
    return null;
  }
  router = renderSection(
    <>
      <Host />
      <NotificationCenter />
      <RunsRoute />
    </>,
    { client: wire.client },
  ).router;
  await userEvent.click(await screen.findByRole("button", { name: "알림 1개" }));
  await userEvent.click(await screen.findByRole("button", { name: /예약 실행 실패/ }));
  expect(await pane().findByText("PID 987")).toBeVisible();
  expect(pane().getByRole("heading", { name: "검사/test" })).toBeVisible();
  expect(useCurrentProject.getState().id).toBe("other");
  await waitFor(() => expect(deliver).toBeDefined());
  await act(async () => deliver({ payload: { sequence: 2, to: "/runs", search: { projectId: "p", runId: "run-1" } } }));
  expect(await pane().findByText("PID 111")).toBeVisible();
  await waitFor(() => expect(mocks.invoke).toHaveBeenCalledWith("acknowledge_navigation", { sequence: 2 }));
});

const schedule: Definition = {
  source: "thisPc",
  def: { kind: "schedule", id: "nightly", cron: "0 3 * * *", tz: "Asia/Seoul", task: "build", missed: "skip" },
};

test.each([
  ["never fired", null, "최근 없음", "미실행", "아직 실행하지 않았습니다"],
  ["fired", { at: "2026-01-01T03:00:00Z", result: "succeeded" }, "최근 성공", "성공", "아직 실행하지 않았습니다"],
  [
    "was cut short",
    { at: "2026-01-01T03:00:00Z", result: "unknown" },
    "최근 실행 여부를 알 수 없음 · 저절로 다시 실행하지 않습니다.",
    "실행 여부를 알 수 없음",
    "실행 여부를 알 수 없음",
  ],
] as const)("the row of a schedule that %s says when and what it runs", async (_, last, end, dot, title) => {
  const wire = new RunWire();
  wire.defs = [schedule];
  wire.runs = [];
  const next = new Date(2026, 0, 2, 12, 0);
  wire.schedules = [{ id: "nightly", cron: "0 3 * * *", next: next.toISOString(), last }];
  await show(wire);
  const rows = within(await list().findByRole("region", { name: "예약" }));
  const line = await rows.findByText(`이 PC · 작업 build · 다음 1월 2일 12:00 · ${end}`);
  expect(line).toHaveAttribute("title", `다음 1월 2일 12:00 = ${next.toISOString()} (UTC)`);
  // Without the run of its last start there is nothing to open.
  expect(within(rows.getByTitle(title)).getByRole("img", { name: dot })).toBeVisible();
  expect(rows.getByTitle(title)).toHaveTextContent("nightly");
});

test.each(["a dialog is open", "text is being composed"])(
  "a task address opens its run behind while %s",
  async (when) => {
    const wire = threeRuns();
    await show(wire);
    await userEvent.click(await row("web"));
    await waitFor(() => expect(shown()).toEqual({ kind: "run", id: "run-1" }));
    if (when === "a dialog is open") {
      await userEvent.click(list().getByRole("button", { name: "작업 추가 ▾" }));
      await userEvent.click(await screen.findByRole("menuitem", { name: "직접 추가" }));
      await screen.findByRole("dialog");
    } else {
      const field = document.body.appendChild(document.createElement("input"));
      act(() => void field.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true })));
    }
    act(() => revealRun({ kind: "project", id: "p" }, "api"));
    await waitFor(() => expect(panes()).toContainEqual({ kind: "run", id: "run-2" }));
    expect(shown()).toEqual({ kind: "run", id: "run-1" });
    document.body.querySelector(":scope > input")?.remove();
  },
);

test("the mark of the revealed row goes with the next press, and moves with another reveal", async () => {
  await show(threeRuns());
  const marked = () =>
    [...screen.getByRole("complementary", { name: "목록" }).querySelectorAll('[aria-current="true"]')].map((node) =>
      node.getAttribute("aria-label"),
    );
  await row("web");
  act(() => revealRun({ kind: "project", id: "p" }, "api"));
  await waitFor(() => expect(marked()).toEqual(["api 로그"]));
  act(() => revealRun({ kind: "project", id: "p" }, "db"));
  await waitFor(() => expect(marked()).toEqual(["db 로그"]));
  await userEvent.click(await row("web"));
  expect(marked()).toEqual([]);
});
