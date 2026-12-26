import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { DefineRun, Definition, RunDef, RunOwner, ScheduleUse } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { RunsRoute } from "./RunsRoute";
import { useExpandedRows, useRunFilters } from "./runFilterStore";
import { useRunReveal } from "./runReveal";
import { RunWire, runFixture } from "./test-wire";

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

const taskOf = (id: string, ...dependsOn: string[]): Definition => ({
  source: "thisPc",
  def: {
    kind: "task",
    id,
    command: `run ${id}`,
    cwd: "/home/me/notes",
    env: {},
    target: "linux",
    dependsOn,
    worktree: null,
    secrets: [],
  },
});
const nightly: Definition = {
  source: "thisPc",
  def: { kind: "schedule", id: "nightly", task: "build", cron: "0 9 * * *", tz: null, missed: "skip" },
};
const consent = (use: ScheduleUse) => [{ id: "nightly", cron: "0 9 * * *", next: null, last: null, consent: use }];
/** The schedule `nightly` starts `build`, which needs `prepare`. */
function scheduleWire(owner: RunOwner["kind"] = "personal", use: ScheduleUse = "on") {
  const wire = new RunWire();
  const defs = [taskOf("build", "prepare"), taskOf("prepare"), nightly];
  wire.defs = owner === "project" ? defs : [];
  wire.personal = owner === "personal" ? defs : [];
  wire.runs = [];
  wire.containers = [];
  wire.projects = [{ id: "p", name: "devbox", path: "/fixture/devbox", favorite: false, addedMs: 1 }];
  wire.schedules = consent(use);
  return wire;
}
async function choose(wire: RunWire, id: string, item: string) {
  renderSection(<RunsRoute />, { client: wire.client });
  await userEvent.click(await screen.findByRole("button", { name: `${id} 더 보기` }));
  await userEvent.click(await screen.findByRole("menuitem", { name: item }));
  return screen.findByRole("dialog");
}

test.each(["personal", "project"] as const)("a %s task that a schedule starts cannot be deleted", async (owner) => {
  const wire = scheduleWire(owner);
  const dialog = await choose(wire, "build", "삭제");
  expect(dialog).toHaveAccessibleName("작업 정의 삭제");
  expect(dialog).toHaveTextContent("‘build’ 정의는 지금 삭제할 수 없습니다.");
  expect(dialog).toHaveTextContent("이 정의를 쓰는 항목을 먼저 바꾸거나 삭제해 주세요: 예약 ‘nightly’.");
  expect(dialog).not.toHaveTextContent("정의를 삭제합니다");
  expect(within(dialog).getAllByRole("button")).toEqual([within(dialog).getByRole("button", { name: "닫기" })]);
  await userEvent.click(within(dialog).getByRole("button", { name: "닫기" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.requests("runtime.undefine")).toHaveLength(0);
});

const SCHEDULES = /이 변경을 확인할 때까지 실행하지 않는 예약/;
const LIVE = "이미 실행 중인 것은 바꾸기 전 내용으로 계속합니다.";
/** Adds `typed` to the command of `prepare`, which is open, and saves it. `after` is what the daemon says then. */
async function save(wire: RunWire, typed: string, after: ScheduleUse) {
  if (typed) await userEvent.type(screen.getByRole("textbox", { name: "명령" }), typed);
  const sent = wire.requests("runtime.define").length;
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(sent + 1));
  const { def } = wire.request("runtime.define", -1).params as DefineRun;
  const definition: Definition = { source: "thisPc", def: def as RunDef };
  wire.personal = wire.personal.map((row) => (row.def.id === def.id ? definition : row));
  wire.schedules = consent(after);
  await act(async () => wire.reply("runtime.define", { rev: "2", definition }));
  expect(await screen.findByText("저장했습니다.")).toBeVisible();
}

test("a saved step names the schedule that waits for a confirmation now", async () => {
  const wire = scheduleWire();
  await choose(wire, "prepare", "수정");
  await save(wire, " -v", "changed");
  expect(await screen.findByText(SCHEDULES)).toHaveTextContent(
    "이 변경을 확인할 때까지 실행하지 않는 예약: ‘nightly’. 목록의 예약 행에서 확인해 주세요.",
  );
  // Nothing of it runs.
  expect(screen.queryByText(LIVE)).toBeNull();
});

test("a schedule that a filter hides is named as well", async () => {
  const wire = scheduleWire();
  useRunFilters.getState().set({ text: "prepare" });
  await choose(wire, "prepare", "수정");
  expect(wire.requests("runtime.schedules")).toHaveLength(0);
  await save(wire, " -v", "changed");
  expect(await screen.findByText(SCHEDULES)).toHaveTextContent("‘nightly’");
});

test.each([
  ["is not used", " -v", "off", "off"],
  ["still runs what was confirmed", "", "on", "on"],
] as const)("a schedule that %s is not named", async (_, typed, before, after) => {
  const wire = scheduleWire("personal", before);
  await choose(wire, "prepare", "수정");
  const reads = wire.requests("runtime.overview").length;
  await save(wire, typed, after);
  await waitFor(() => expect(wire.requests("runtime.overview").length).toBeGreaterThan(reads));
  expect(screen.queryByText(SCHEDULES)).toBeNull();
});

test("a live run keeps what it was started with, and the window says so", async () => {
  const wire = scheduleWire();
  wire.runs = [{ ...runFixture, id: "run-9", defId: "prepare", kind: "task", projectId: null, state: "running" }];
  await choose(wire, "prepare", "수정");
  await save(wire, "", "on");
  expect(screen.queryByText(LIVE)).toBeNull();
  await save(wire, " -v", "changed");
  expect(await screen.findByText(LIVE)).toBeVisible();
});

test("review checks the actual consent when reverting under a filter", async () => {
  const wire = scheduleWire("personal", "changed");
  useRunFilters.getState().set({ text: "prepare" });
  await choose(wire, "prepare", "수정");
  await save(wire, " original", "on");
  expect(screen.queryByText(SCHEDULES)).toBeNull();
  await waitFor(() => expect(wire.requests("runtime.schedules")).toHaveLength(1));
  expect(wire.request("runtime.schedules").params).toEqual({ owner: { kind: "personal" } });
  expect(screen.queryByText(SCHEDULES)).toBeNull();
});

test("while the schedule check is pending or failed, the affected schedule is named without a decision", async () => {
  const wire = scheduleWire("personal", "changed");
  const deliver = wire.deliver.bind(wire);
  wire.deliver = (message: unknown) => {
    const answer = message as { type?: string; id?: number; result?: { items?: { consent?: ScheduleUse }[] } };
    if (answer.type === "response" && answer.result?.items?.[0]?.consent) return;
    deliver(message);
  };
  await choose(wire, "prepare", "수정");
  await save(wire, " -v", "changed");
  const affected = /이 작업을 쓰는 예약/;
  expect(await screen.findByText(affected)).toHaveTextContent("nightly");
  expect(screen.queryByText(SCHEDULES)).toBeNull();
  const { id } = wire.request("runtime.schedules");
  await act(async () => deliver({ type: "response", id, error: { code: "internal" } }));
  expect(screen.getByText(affected)).toHaveTextContent("nightly");
  expect(screen.queryByText(SCHEDULES)).toBeNull();
});

test("a temporarily unavailable second folder does not require new consent", async () => {
  const wire = scheduleWire("personal", "changed");
  await choose(wire, "prepare", "수정");
  await save(wire, " original", "unavailable");
  const dialog = within(screen.getByRole("dialog"));
  expect(await dialog.findByText(/확인한 폴더가 다시 열리면/)).toHaveTextContent("nightly");
  expect(screen.queryByText(SCHEDULES)).toBeNull();
});
