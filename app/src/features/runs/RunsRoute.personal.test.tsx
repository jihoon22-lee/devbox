import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Definition, Run, RunOwner } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { RunsRoute } from "./RunsRoute";
import { useExpandedRows, useRunFilters } from "./runFilterStore";
import { useRunReveal } from "./runReveal";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

const personal: RunOwner = { kind: "personal" };
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: undefined, unlinked: false });
  useRunReveal.setState({ target: undefined });
  useRunFilters.getState().clear();
  useExpandedRows.setState({ keys: new Set() });
});
afterEach(() => {
  cleanup();
  resetWorkbench();
  useToasts.setState({ items: [] });
  useCurrentProject.setState({ id: undefined, unlinked: false });
});

const taskOf = (id: string, over: Partial<Extract<Definition["def"], { kind: "task" }>> = {}): Definition => ({
  source: "thisPc",
  def: {
    kind: "task",
    id,
    command: `run ${id}`,
    cwd: "/home/me/notes",
    env: {},
    target: "linux",
    dependsOn: [],
    worktree: null,
    secrets: [],
    ...over,
  },
});
const mine = (defId: string, id: string, over: Partial<Run> = {}): Run => ({
  ...runFixture,
  id,
  defId,
  projectId: null,
  ...over,
});
/** Personal definitions only; `projects` are registered but own nothing. */
function personalWire(...personal: Definition[]) {
  const wire = new RunWire();
  wire.defs = [];
  wire.runs = [];
  wire.containers = [];
  wire.projects = [];
  wire.personal = personal;
  return wire;
}
async function show(wire: RunWire) {
  renderSection(<RunsRoute />, { client: wire.client });
  await screen.findByRole("complementary", { name: "목록" });
}
const list = () => within(screen.getByRole("complementary", { name: "목록" }));
const shown = () => activePane(useWorkbench.getState().layout);
const press = async (name: string) => userEvent.click(await list().findByRole("button", { name }));
const pick = async (button: string, item: string) => {
  await press(button);
  await userEvent.click(await screen.findByRole("menuitem", { name: item }));
};
const reject = (wire: RunWire, method: string, code: string, detail?: unknown) =>
  act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code, detail } }));

test("without any project a personal task is added, saved and started, and its run opens", async () => {
  const wire = personalWire();
  await show(wire);
  await pick("작업 추가 ▾", "직접 추가");
  const where = within(await screen.findByRole("dialog", { name: "작업을 둘 곳" }));
  const places = where.getByRole("combobox", { name: "작업을 둘 곳" });
  expect(places).toHaveDisplayValue("개인 (이 PC에만 저장)");
  await userEvent.click(where.getByRole("button", { name: "계속" }));

  await userEvent.type(await screen.findByLabelText("작업 이름 (식별자)"), "backup");
  await userEvent.type(screen.getByRole("textbox", { name: "명령" }), "run backup");
  await userEvent.click(screen.getByRole("button", { name: "폴더 선택…" }));
  const folder = await screen.findByRole("textbox", { name: "폴더" });
  await userEvent.clear(folder);
  await userEvent.type(folder, "/home/me/notes");
  await userEvent.click(screen.getByRole("button", { name: "선택" }));
  await waitFor(() => expect(wire.requests("runtime.resolve_folder")).toHaveLength(1));
  await act(async () => wire.reply("runtime.resolve_folder", { path: "/home/me/notes" }));
  await userEvent.click(await screen.findByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const definition = taskOf("backup");
  expect(wire.request("runtime.define").params).toEqual({ owner: personal, def: definition.def, saveTo: "thisPc" });
  wire.personal = [definition];
  await act(async () => wire.reply("runtime.define", { rev: "2", definition }));
  await userEvent.click(await screen.findByRole("button", { name: "닫기" }));

  await press("backup 시작");
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  expect(wire.request("runtime.start").params).toEqual({ owner: personal, id: "backup", worktree: null });
  const run = mine("backup", "run-9", { kind: "task" });
  wire.runs = [run];
  wire.records = { "run-9": run };
  await act(async () => wire.reply("runtime.start", run));
  await waitFor(() => expect(shown()).toEqual({ kind: "run", id: "run-9" }));
  // Nothing asked a project for its approval.
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
});

test("a start cut off by a disconnect is sent once", async () => {
  const wire = personalWire(taskOf("backup"));
  await show(wire);
  await press("backup 시작");
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  await act(async () => wire.close());
  expect(await list().findByRole("alert")).toBeVisible();
  // The daemon had it: the list that is read after the connection is back has the one run.
  wire.runs = [mine("backup", "run-9", { kind: "task" })];
  await act(async () => wire.connect());
  expect(await list().findByRole("button", { name: "backup 로그" }, { timeout: 3_000 })).toBeVisible();
  expect(list().getAllByRole("button", { name: "backup 중지" })).toHaveLength(1);
  expect(list().queryByRole("button", { name: "backup 시작" })).toBeNull();
  expect(wire.requests("runtime.start")).toHaveLength(1);
});

test("a start that never reached the daemon leaves no run and can be pressed again", async () => {
  const wire = personalWire(taskOf("backup"));
  await show(wire);
  await press("backup 시작");
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  const reads = wire.requests("runtime.overview").length;
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("runtime.overview").length).toBeGreaterThan(reads));
  expect(list().queryByRole("button", { name: "backup 로그" })).toBeNull();
  expect(wire.requests("runtime.start")).toHaveLength(1);
  await press("backup 시작");
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(2));
});

test("a personal window stays personal when the scope becomes a project", async () => {
  const wire = personalWire(taskOf("backup"));
  await show(wire);
  await pick("backup 더 보기", "수정");
  expect(await screen.findByRole("heading", { name: "개인 작업 수정" })).toBeVisible();
  act(() => useCurrentProject.getState().set("p"));
  await userEvent.type(screen.getByRole("textbox", { name: "명령" }), " -v");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  expect(wire.request("runtime.define").params).toEqual({
    owner: personal,
    def: taskOf("backup", { command: "run backup -v" }).def,
    saveTo: "thisPc",
    expected: taskOf("backup"),
  });
});

const PROJECT = { id: "p", name: "alpha", path: "/work/alpha", favorite: false, addedMs: 1 };
const web = (command: string): Definition => ({
  source: "thisPc",
  def: { ...serviceDefinition.def, command } as Definition["def"],
});
/** `web` in the project and as a personal service. */
function twoWebs(...runs: Run[]) {
  const wire = personalWire(web("mine"));
  wire.projects = [PROJECT];
  wire.defs = [web("theirs")];
  wire.runs = runs;
  return wire;
}

test.each([
  ["web · 개인", { owner: personal }, "mine", "personal/service/web"],
  ["web · alpha", { projectId: "p" }, "theirs", "project:p/service/web"],
])("the buttons of %s send its own owner", async (label, owner, command, key) => {
  const wire = twoWebs();
  await show(wire);
  const start = await list().findByRole("button", { name: `${label} 시작` });
  expect(start.closest("[data-run-row]")).toHaveAttribute("data-run-row", key);
  await userEvent.click(start);
  await waitFor(() => expect(wire.requests("runtime.start")).toHaveLength(1));
  expect(wire.request("runtime.start").params).toEqual({ ...owner, id: "web", worktree: null });
  await reject(wire, "runtime.start", "runtime.dependency_failed", { id: "web", run_id: "db-1", attempt_id: "a-1" });
  expect(await screen.findByRole("button", { name: "실패 지점 로그 열기" })).toBeVisible();

  await pick(`${label} 더 보기`, "수정");
  expect(await screen.findByRole("textbox", { name: "명령" })).toHaveValue(command);
  expect(wire.request("runtime.list", -1).params).toEqual({ ...owner, cursor: null });
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));

  await pick(`${label} 더 보기`, "삭제");
  const dialog = await screen.findByRole("dialog", { name: "서비스 정의 삭제" });
  await userEvent.click(within(dialog).getByRole("button", { name: "삭제" }));
  await waitFor(() => expect(wire.requests("runtime.undefine")).toHaveLength(1));
  expect(wire.request("runtime.undefine").params).toEqual({ ...owner, id: "web", expected: web(command) });
});

test("[중지] of one of two services of a name goes to its own run", async () => {
  const wire = twoWebs(mine("web", "run-mine"), { ...runFixture, id: "run-theirs" });
  await show(wire);
  await press("web · 개인 중지");
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(1));
  expect(wire.request("runtime.stop").params).toEqual({ runId: "run-mine" });
  await act(async () => wire.reply("runtime.stop", mine("web", "run-mine", { state: "stopped" })));
  await waitFor(() => expect(list().getByRole("button", { name: "web · alpha 중지" })).toBeEnabled());
  await press("web · alpha 중지");
  await waitFor(() => expect(wire.requests("runtime.stop")).toHaveLength(2));
  expect(wire.request("runtime.stop", 1).params).toEqual({ runId: "run-theirs" });
});

test.each(["시작", "재시작"])("[수정] of a %s that a changed folder stopped opens the step it names", async (name) => {
  const wire = personalWire(taskOf("backup", { dependsOn: ["prepare"] }), taskOf("prepare"));
  // The same name in a project is not the step that was refused.
  wire.defs = [taskOf("prepare", { command: "theirs" })];
  if (name === "재시작") wire.runs = [mine("backup", "run-1", { kind: "task", state: "exited", pid: null })];
  await show(wire);
  if (name === "시작") await press("backup 시작");
  else await pick("backup 더 보기", "재시작");
  const method = name === "시작" ? "runtime.start" : "runtime.restart";
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  await reject(wire, method, "runtime.folder_changed", { id: "prepare", path: "/home/me/notes" });
  const alert = await list().findByRole("alert");
  expect(alert).toHaveTextContent("‘prepare’의 폴더가 없거나 다른 곳을 가리킵니다.");
  await userEvent.click(within(alert).getByRole("button", { name: "수정" }));
  expect(await screen.findByRole("heading", { name: "개인 작업 수정" })).toBeVisible();
  expect(screen.getByLabelText("작업 이름 (식별자)")).toHaveValue("prepare");
  expect(screen.getByRole("textbox", { name: "명령" })).toHaveValue("run prepare");
});

test.each([
  ["전체", false],
  ["미연결", true],
])("[%s] shows the personal rows under their owner, and no empty group", async (_, unlinked) => {
  useCurrentProject.setState({ id: undefined, unlinked });
  const wire = personalWire(taskOf("backup"));
  await show(wire);
  expect(await list().findByText("개인 · 이 PC · 실행 기록 없음 · 재시작 0회")).toBeVisible();
  expect(document.querySelector('[data-run-row="personal/task/backup"]')).toBeVisible();
  expect(list().getByRole("region", { name: "작업" })).toBeVisible();
  for (const name of ["서비스", "예약"]) expect(list().queryByRole("region", { name })).toBeNull();
  expect(list().queryByText("미연결 항목이 없습니다.")).toBeNull();
});

test("an empty [미연결] offers to add a task", async () => {
  useCurrentProject.setState({ id: undefined, unlinked: true });
  await show(personalWire());
  expect(await list().findByText("미연결 항목이 없습니다.")).toBeVisible();
  await press("작업 추가");
  expect(await screen.findByRole("dialog", { name: "작업을 둘 곳" })).toBeVisible();
});

test("without a project the personal rows come before the offer to add one", async () => {
  await show(personalWire(taskOf("backup")));
  const row = await list().findByRole("button", { name: "backup 시작" });
  const offer = await list().findByText("등록된 프로젝트가 없습니다");
  expect(row.compareDocumentPosition(offer)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
});

test("a project's menu ends with another place, which starts at that project", async () => {
  useCurrentProject.setState({ id: "p", unlinked: false });
  const wire = personalWire();
  wire.projects = [{ ...PROJECT, id: "a", name: "first" }, PROJECT];
  await show(wire);
  await press("작업 추가 ▾");
  expect((await screen.findAllByRole("menuitem")).map((item) => item.textContent)).toEqual([
    "직접 추가",
    "자동 감지 제안",
    "다른 곳에 추가…",
  ]);
  await userEvent.click(screen.getByRole("menuitem", { name: "다른 곳에 추가…" }));
  const dialog = within(await screen.findByRole("dialog", { name: "작업을 둘 곳" }));
  const places = await dialog.findByRole("combobox", { name: "작업을 둘 곳" });
  expect(places).toHaveDisplayValue("alpha");
  expect(within(places).getAllByRole("option")[0]).toHaveTextContent("개인 (이 PC에만 저장)");
  await userEvent.selectOptions(places, "개인 (이 PC에만 저장)");
  await userEvent.click(dialog.getByRole("button", { name: "계속" }));
  expect(await screen.findByRole("dialog", { name: "개인 작업 추가" })).toBeVisible();
  expect(useCurrentProject.getState().id).toBe("p");
});
