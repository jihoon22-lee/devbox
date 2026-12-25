import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { streamFrame } from "../../rpc/frame";
import type { Run } from "../../rpc/gen/rpc";
import { activeSource } from "../../shell/startSource";
import { useToasts } from "../../ui";
import { activePane, targetsIn } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { usePinnedLogSources } from "./pinnedSources";
import { RunsRoute } from "./RunsRoute";
import { RunWire, runFixture } from "./test-wire";

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: "p", unlinked: false });
});
afterEach(() => {
  cleanup();
  resetWorkbench();
  useToasts.setState({ items: [] });
  useCurrentProject.setState({ id: undefined, unlinked: false });
});

const panes = () => useWorkbench.getState().layout.tabs.flatMap((tab) => targetsIn(tab.root));
const pane = () => within(screen.getByRole("tabpanel"));
async function show(wire: RunWire) {
  const view = renderSection(<RunsRoute />, { client: wire.client });
  await screen.findByRole("complementary", { name: "목록" });
  return view;
}
async function open(wire: RunWire, id = runFixture.id) {
  await show(wire);
  act(() => void openTarget({ kind: "run", id }));
}
const ended = (id: string, startedMs: number, code = 0): Run => ({
  ...runFixture,
  id,
  state: "exited",
  exit: { attemptId: `attempt-${id}`, code, endedMs: startedMs + 500, by: "wrapper" },
  startedMs,
  endedMs: startedMs + 500,
});

test("a run that is gone says so and closes", async () => {
  const wire = new RunWire();
  const original = wire.deliver.bind(wire);
  wire.deliver = (message: unknown) => {
    const response = message as { type?: string; result?: { run?: unknown } };
    if (response.type === "response" && response.result?.run)
      return original({ ...response, result: undefined, error: { code: "runtime.run_not_found" } });
    original(message);
  };
  await open(wire);
  expect(await pane().findByText("실행 기록을 찾을 수 없습니다")).toBeVisible();
  expect(pane().getByText("기록이 지워졌거나 다른 데몬의 실행입니다.")).toBeVisible();
  expect(wire.requests("logs.open")).toHaveLength(0);
  await userEvent.click(pane().getByRole("button", { name: "닫기" }));
  expect(panes()).toEqual([]);
});

test("another failure offers to read the run again", async () => {
  const wire = new RunWire();
  const original = wire.deliver.bind(wire);
  let fails = true;
  wire.deliver = (message: unknown) => {
    const response = message as { type?: string; result?: { run?: unknown } };
    if (fails && response.type === "response" && response.result?.run)
      return original({ ...response, result: undefined, error: { code: "internal" } });
    original(message);
  };
  await open(wire);
  const retry = await pane().findByRole("button", { name: "다시 시도" });
  fails = false;
  await userEvent.click(retry);
  expect(await pane().findByText("PID 111")).toBeVisible();
});

test("the run's folder is where a new shell starts, only while its log is shown alone in the active pane", async () => {
  const wire = new RunWire();
  wire.cwd = "/owned/run";
  await open(wire);
  const folder = { kind: "folder", path: "/owned/run" };
  await waitFor(() => expect(activeSource()).toEqual(folder));
  await userEvent.click(await pane().findByRole("button", { name: "소스 추가" }));
  await userEvent.selectOptions(pane().getByRole("combobox", { name: "소스 종류" }), "file");
  await userEvent.type(pane().getByRole("textbox", { name: "소스 경로 또는 ID" }), "/owned/other.log");
  await userEvent.click(pane().getByRole("button", { name: "추가" }));
  expect(activeSource()).toBeUndefined();
  await userEvent.click(pane().getByRole("button", { name: /other\.log 소스 제거/ }));
  expect(activeSource()).toEqual(folder);
  // Without the run itself the log is not that run's any more.
  await userEvent.click(pane().getByRole("button", { name: "run:run-1 소스 제거" }));
  expect(activeSource()).toBeUndefined();
});

test("a container pane offers no folder", async () => {
  const wire = new RunWire();
  wire.cwd = "/owned/run";
  await open(wire);
  await waitFor(() => expect(activeSource()).toBeDefined());
  act(() => void openTarget({ kind: "container", id: wire.containers[0]!.id }));
  expect(await pane().findByRole("heading", { name: "owned-container" })).toBeVisible();
  expect(activeSource()).toBeUndefined();
});

test("a container that disappeared says so and closes", async () => {
  const wire = new RunWire();
  wire.containers = [];
  await show(wire);
  act(() => void openTarget({ kind: "container", id: "c".repeat(64) }));
  expect(await pane().findByText("컨테이너를 찾을 수 없습니다")).toBeVisible();
  await userEvent.click(pane().getByRole("button", { name: "닫기" }));
  expect(panes()).toEqual([]);
});

test("a container without a project keeps its one log while the scope changes", async () => {
  const wire = new RunWire();
  const id = wire.containers[0]!.id;
  wire.containers = [{ ...wire.containers[0]!, projectId: undefined }];
  await show(wire);
  act(() => void openTarget({ kind: "container", id }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => {});
  const line = { src: { kind: "container", id }, ts: "2026-01-01T00:00:00Z", stream: "stdout", text: "kept line" };
  act(() => {
    for (const listen of wire.frames)
      listen(streamFrame(101, 0, new TextEncoder().encode(`${JSON.stringify(line)}\n`)));
  });
  // jsdom draws no rows; the count says they are there.
  expect(await pane().findByText(/· 1줄/)).toBeVisible();
  for (const change of [
    () => useCurrentProject.getState().set("q"),
    () => useCurrentProject.getState().set(undefined),
    () => useCurrentProject.getState().showUnlinked(),
  ]) {
    await act(async () => change());
    expect(pane().getByText(/· 1줄/)).toBeVisible();
  }
  expect(wire.requests("logs.open")).toHaveLength(1);
});

test.each([
  ["cliMissing", "Docker가 설치되어 있지 않습니다."],
  ["daemonUnavailable", "Docker가 답하지 않습니다."],
] as const)("a container pane without Docker (%s) says Docker's reason", async (reason, text) => {
  const wire = new RunWire();
  wire.dockerMissing = reason;
  await show(wire);
  act(() => void openTarget({ kind: "container", id: "c".repeat(64) }));
  expect(await pane().findByText(text)).toBeVisible();
  expect(pane().queryByText("컨테이너를 찾을 수 없습니다")).toBeNull();
  expect(pane().getByRole("button", { name: "닫기" })).toBeVisible();
});

test.each([
  ["runtime.container_timeout", "Docker가 3초 안에 답하지 않았습니다."],
  ["internal", "컨테이너를 읽지 못했습니다."],
])("a container pane whose later read fails (%s) keeps its log and says when it last read", async (code, text) => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const wire = new RunWire();
  await show(wire);
  act(() => void openTarget({ kind: "container", id: wire.containers[0]!.id }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  wire.containersError = code;
  await act(() => vi.advanceTimersByTimeAsync(5000));
  expect(await pane().findByText(/에 읽은 목록입니다\./)).toHaveTextContent(text);
  expect(pane().getByRole("button", { name: "다시 시도" })).toBeVisible();
  expect(pane().getByRole("heading", { name: "owned-container" })).toBeVisible();
  expect(pane().getByRole("region", { name: "실행 로그" })).toBeVisible();
  expect(wire.requests("logs.open")).toHaveLength(1);
  vi.useRealTimers();
});

test("지난 실행에서 old를 고르면 같은 칸이 그 실행을 보이고 상자가 초점을 지킨다", async () => {
  const wire = new RunWire();
  const latest: Run = { ...runFixture, id: "new", startedMs: 3_000 };
  const old = { ...ended("old", 1_000), pid: 222 };
  wire.records = { new: latest, old };
  // Runs of every definition; the daemon answers only web's.
  wire.history = [latest, { ...runFixture, id: "api-run", defId: "api", startedMs: 2_000 }, old];
  await open(wire, "new");
  const picker = await pane().findByRole("combobox", { name: "지난 실행" });
  expect(wire.request("runtime.runs").params).toEqual({
    projectId: "p",
    defId: "web",
    limit: 100,
    cursor: { at: "newest" },
  });
  expect(pane().getByText("최근 것부터 2개")).toBeVisible();
  const options = within(picker).getAllByRole("option");
  expect(options.map((option) => option.getAttribute("value"))).toEqual(["new", "old"]);
  expect(options[1]).toHaveTextContent(/ · 종료 코드 0 · old$/);
  expect(picker).toHaveValue("new");
  picker.focus();
  await userEvent.selectOptions(picker, "old");
  expect(await pane().findByText("PID 222")).toBeVisible();
  expect(panes()).toEqual([{ kind: "run", id: "old" }]);
  expect(pane().getByRole("heading", { name: "web" })).toBeVisible();
  expect(pane().getByRole("combobox", { name: "지난 실행" })).toBe(picker);
  expect(document.activeElement).toBe(picker);
  expect(picker).toHaveValue("old");
});

test("a past run open in another pane is gone to, and no pane changes", async () => {
  const wire = new RunWire();
  const old = { ...ended("old", 1_000), pid: 222 };
  const latest: Run = { ...runFixture, id: "new", startedMs: 3_000 };
  wire.records = { new: latest, old };
  wire.history = [latest, old];
  await open(wire, "old");
  act(() => void openTarget({ kind: "run", id: "new" }, { place: "right" }));
  const picker = await waitFor(() => {
    const found = document.querySelector('[data-pane-target="run:new"] select[aria-label="지난 실행"]');
    expect(found).not.toBeNull();
    return found as HTMLSelectElement;
  });
  await userEvent.selectOptions(picker, "old");
  expect(panes()).toEqual([
    { kind: "run", id: "old" },
    { kind: "run", id: "new" },
  ]);
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "run", id: "old" });
});

test("지난 실행은 같은 초에 시작한 실행을 실행 ID 앞 8자로 구별한다", async () => {
  const wire = new RunWire();
  const latest = ended("750832aa1b2c4d5e8f90a1b2c3d4e5f6", 2_000, 3);
  wire.selected = latest;
  wire.history = [latest, ended("1f0e2d3c4b5a69788796a5b4c3d2e1f0", 2_000, 3)];
  await open(wire, latest.id);
  const picker = await pane().findByRole("combobox", { name: "지난 실행" });
  const time = new Date(2_000).toLocaleString("ko-KR");
  expect(
    within(picker)
      .getAllByRole("option")
      .map((option) => option.textContent),
  ).toEqual([`${time} · 종료 코드 3 · 750832aa`, `${time} · 종료 코드 3 · 1f0e2d3c`]);
});

test("지난 실행 목록을 읽지 못하면 그 자리에서 다시 불러온다", async () => {
  const wire = new RunWire();
  wire.history = [{ ...runFixture }, { ...runFixture, id: "old", startedMs: 0 }];
  wire.historyFails = true;
  await open(wire);
  const alert = await pane().findByRole("alert");
  expect(alert).toHaveTextContent("지난 실행 목록을 불러오지 못했습니다.");
  expect(pane().queryByRole("combobox", { name: "지난 실행" })).toBeNull();
  wire.historyFails = false;
  await userEvent.click(within(alert).getByRole("button", { name: "다시 불러오기" }));
  expect(await pane().findByRole("combobox", { name: "지난 실행" })).toHaveValue("run-1");
  expect(pane().queryByRole("alert")).toBeNull();
});

test("pinning a run of another project than the current one says where it went", async () => {
  usePinnedLogSources.setState({ byOwner: {} });
  const wire = new RunWire();
  await open(wire);
  await userEvent.click(await pane().findByRole("button", { name: "하단 로그에 고정" }));
  expect(usePinnedLogSources.getState().byOwner["project:p"]).toEqual([{ kind: "run", runId: "run-1" }]);
  expect(useToasts.getState().items).toEqual([]);
  act(() => useCurrentProject.getState().set("q"));
  await waitFor(() => expect(wire.requests("projects.list").length).toBeGreaterThan(0));
  await act(async () =>
    wire.reply("projects.list", {
      rev: "1",
      items: [{ id: "p", name: "alpha", path: "/a", favorite: false, addedMs: 1 }],
    }),
  );
  await userEvent.click(pane().getByRole("button", { name: "하단 로그에 고정" }));
  expect(useToasts.getState().items.map((item) => item.title)).toEqual(["alpha의 하단 로그에 고정했습니다"]);
});

const mine: Run = { ...runFixture, id: "mine", projectId: null, defId: "backup" };

test("a personal run's pane has its name, its past runs and the pin of the personal list", async () => {
  usePinnedLogSources.setState({ byOwner: {} });
  const wire = new RunWire();
  wire.records = { mine };
  wire.history = [mine, { ...ended("old", 0), projectId: null, defId: "backup" }];
  wire.ports = [{ port: 4000, runId: "mine" }];
  await open(wire, "mine");
  expect(await pane().findByRole("heading", { name: "backup" })).toBeVisible();
  expect(await pane().findByRole("combobox", { name: "지난 실행" })).toHaveValue("mine");
  const past = { owner: { kind: "personal" }, projectId: null, defId: "backup", limit: 100, cursor: { at: "newest" } };
  for (const { params } of wire.requests("runtime.runs")) expect(params).toEqual(past);
  expect(await pane().findByRole("button", { name: "포트 4000 브라우저로 열기" })).toBeVisible();
  // The bottom logs on screen are the ones of project `p`.
  await userEvent.click(pane().getByRole("button", { name: "하단 로그에 고정" }));
  expect(usePinnedLogSources.getState().byOwner).toEqual({ personal: [{ kind: "run", runId: "mine" }] });
  expect(useToasts.getState().items.map((item) => item.title)).toEqual(["개인의 하단 로그에 고정했습니다"]);
  useToasts.setState({ items: [] });
  act(() => useCurrentProject.getState().showUnlinked());
  await userEvent.click(pane().getByRole("button", { name: "하단 로그에 고정" }));
  expect(useToasts.getState().items).toEqual([]);
});

test("review offers external editors directly for a personal run without projects", async () => {
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(900);
  const wire = new RunWire();
  wire.records = { mine };
  wire.projects = [];
  await open(wire, "mine");
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  await act(async () => {});
  expect(pane().getByRole("combobox", { name: "파일 위치 열기" })).toHaveValue("vscode");
  expect(pane().queryByRole("option", { name: "Devbox 코드 편집기" })).toBeNull();
  const source = { kind: "run", runId: "mine" };
  const line = { src: source, ts: "2026-01-01T00:00:00Z", stream: "stderr", text: "at src/a.ts:3:1" };
  act(() => {
    for (const listen of wire.frames)
      listen(streamFrame(101, 0, new TextEncoder().encode(`${JSON.stringify(line)}\n`)));
  });
  await userEvent.click(await pane().findByRole("button", { name: "src/a.ts:3:1" }));
  await waitFor(() => expect(wire.requests("observe.resolve_location")).toHaveLength(1));
  expect(wire.request("observe.resolve_location").params).toEqual({ path: "src/a.ts", line: 3, column: 1, source });
  await act(async () =>
    wire.reply("observe.resolve_location", { path: "/home/me/tools/src/a.ts", line: 3, column: 1 }),
  );
  expect(await pane().findByRole("alert")).toHaveTextContent(
    "파일 위치를 열지 못했습니다. 파일 위치는 Windows 앱에서 외부 편집기로 열 수 있습니다.",
  );
  vi.restoreAllMocks();
});

test("전체에서 고정하면 그 프로젝트의 목록이라고 알린다", async () => {
  usePinnedLogSources.setState({ byOwner: {} });
  const wire = new RunWire();
  await open(wire);
  act(() => useCurrentProject.getState().set(undefined));
  await waitFor(() => expect(wire.requests("projects.list").length).toBeGreaterThan(0));
  await act(async () =>
    wire.reply("projects.list", {
      rev: "1",
      items: [{ id: "p", name: "alpha", path: "/a", favorite: false, addedMs: 1 }],
    }),
  );
  await userEvent.click(await pane().findByRole("button", { name: "하단 로그에 고정" }));
  expect(Object.keys(usePinnedLogSources.getState().byOwner)).toEqual(["project:p"]);
  expect(useToasts.getState().items.map((item) => item.title)).toEqual(["alpha의 하단 로그에 고정했습니다"]);
});

test.each([
  [false, { personal: [{ kind: "container", id: "c".repeat(64) }] }, "전체·미연결의 하단 로그에 고정했습니다"],
  [true, {}, "이 컨테이너가 어느 프로젝트의 것인지 아직 알 수 없습니다."],
])("소속 없는 컨테이너의 고정 (프로젝트 목록을 못 읽음: %s)", async (unread, pinned, title) => {
  usePinnedLogSources.setState({ byOwner: {} });
  const wire = new RunWire();
  wire.projectsUnavailable = unread;
  wire.containers = [{ ...wire.containers[0]!, id: "c".repeat(64), projectId: undefined }];
  await show(wire);
  act(() => useCurrentProject.getState().set("p"));
  act(() => void openTarget({ kind: "container", id: "c".repeat(64) }));
  await userEvent.click(await pane().findByRole("button", { name: "하단 로그에 고정" }));
  expect(usePinnedLogSources.getState().byOwner).toEqual(pinned);
  expect(useToasts.getState().items.map((item) => item.title)).toEqual([title]);
});

test("범위를 바꿔도 본문의 로그 칸은 다시 열지 않는다", async () => {
  const wire = new RunWire();
  await show(wire);
  act(() => void openTarget({ kind: "container", id: wire.containers[0]!.id }));
  await waitFor(() => expect(wire.requests("logs.open")).toHaveLength(1));
  for (const id of ["q", undefined]) act(() => useCurrentProject.getState().set(id));
  act(() => useCurrentProject.getState().showUnlinked());
  await act(async () => {});
  expect(wire.requests("logs.open")).toHaveLength(1);
});

test("[파일 위치 열기] stays while the tab is hidden", async () => {
  const wire = new RunWire();
  await open(wire);
  await userEvent.selectOptions(await pane().findByRole("combobox", { name: "파일 위치 열기" }), "cursor");
  act(() => void openTarget({ kind: "run", id: "other" }));
  act(() => void openTarget({ kind: "run", id: "run-1" }));
  expect(await pane().findByRole("combobox", { name: "파일 위치 열기" })).toHaveValue("cursor");
});

test("ten runtime changes read nothing for the name of a hidden tab", async () => {
  const wire = new RunWire();
  wire.records = { "run-2": { ...runFixture, id: "run-2", defId: "api" } };
  await open(wire, "run-2");
  act(() => void openTarget({ kind: "run", id: "run-1" }));
  await screen.findByRole("tab", { name: "api" });
  const reads = () => wire.requests("runtime.get").filter((m) => (m.params as { runId: string }).runId === "run-2");
  const before = reads().length;
  for (let rev = 2; rev < 12; rev += 1) await act(async () => wire.changed(String(rev)));
  expect(reads()).toHaveLength(before);
});

test("older options mark live states as last seen and follow the shown detail", async () => {
  const wire = new RunWire();
  wire.history = Array.from({ length: 102 }, (_, i) => ({ ...runFixture, id: "r" + i, startedMs: 102 - i }));
  wire.records = { r0: wire.history[0]!, r101: ended("r101", 1) };
  await open(wire, "r0");
  await userEvent.click(await pane().findByRole("button", { name: "이전 실행 더 보기" }));
  const select = await pane().findByRole("combobox", { name: "지난 실행" });
  expect(await within(select).findByText(/ · r100$/)).toHaveTextContent("마지막 확인");
  await userEvent.selectOptions(select, "r101");
  await waitFor(() => expect(within(select).getByText(/ · r101$/)).toHaveTextContent("종료 코드 0"));
});
