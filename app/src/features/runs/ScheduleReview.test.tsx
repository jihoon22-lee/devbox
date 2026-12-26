import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Definition, OverviewRow, RunOwner, SchedulePreviewed, ScheduleUse } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { RunsRoute } from "./RunsRoute";
import { useExpandedRows, useRunFilters } from "./runFilterStore";
import { useRunReveal } from "./runReveal";
import { RunWire } from "./test-wire";

const personal: RunOwner = { kind: "personal" };
beforeEach(() => {
  // The day before the first of the three times.
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date(2026, 11, 24, 12, 0));
  resetWorkbench();
  localStorage.clear();
  useCurrentProject.setState({ id: undefined, unlinked: true });
  useRunReveal.setState({ target: undefined });
  useRunFilters.getState().clear();
  useExpandedRows.setState({ keys: new Set() });
});
afterEach(() => {
  cleanup();
  resetWorkbench();
  useToasts.setState({ items: [] });
  useCurrentProject.setState({ id: undefined, unlinked: false });
  vi.useRealTimers();
});

const NIGHTLY: Definition = {
  source: "thisPc",
  def: { kind: "schedule", id: "nightly", task: "build", cron: "0 9 * * *", tz: null, missed: "skip" },
};
const LONG = `sh -c '${"echo a very long line of a command; ".repeat(40)}'`;
// Every value is there once, so that finding it says that its own field is shown.
const PREVIEW: SchedulePreviewed = {
  digest: "digest-1",
  state: "off",
  schedule: { id: "nightly", task: "build", cron: "0 9 * * *", tz: null, missed: "runOnce" },
  steps: [
    {
      kind: "task",
      id: "prepare",
      command: LONG,
      cwd: "/home/me/two  spaces",
      env: { MODE: "production", EMPTY: "" },
      target: "linux",
      dependsOn: ["fetch, all"],
      worktree: null,
      secrets: ["PREPARE_TOKEN"],
    },
    {
      kind: "service",
      id: "database",
      command: "postgres \u202e-D data\u00a0dir",
      cwd: "/home/me/database",
      env: { PGPORT: "5433" },
      target: "linux",
      dependsOn: ["volume"],
      worktree: null,
      secrets: ["PG_PASSWORD"],
      restart: "onFailure",
      restartSec: 7,
      startLimit: { burst: 3, intervalSec: 61 },
      portsHint: [5434, 5435],
      readyTimeoutSec: 22,
    },
    {
      kind: "task",
      id: "build",
      command: "pnpm build",
      cwd: "/home/me/app",
      env: {},
      target: "linux",
      dependsOn: ["prepare", "database"],
      worktree: null,
      secrets: [],
    },
  ],
  nextMs: [25, 26, 27].map((day) => new Date(2026, 11, day, 9, 0).getTime()),
};
/** With a time zone that is not the one of the PC the tests run on. */
const FAR: SchedulePreviewed = { ...PREVIEW, schedule: { ...PREVIEW.schedule, tz: "Pacific/Chatham" } };

function scheduleWire(consent: ScheduleUse = "off") {
  const wire = new RunWire();
  wire.defs = [];
  wire.runs = [];
  wire.containers = [];
  wire.projects = [];
  wire.personal = [NIGHTLY];
  wire.schedules = [{ id: "nightly", cron: "0 9 * * *", next: null, last: null, consent }];
  return wire;
}
async function show(wire: RunWire) {
  renderSection(<RunsRoute />, { client: wire.client });
  await screen.findByRole("complementary", { name: "목록" });
}
const list = () => within(screen.getByRole("complementary", { name: "목록" }));
const review = () => screen.findByRole("dialog", { name: "예약 사용" });
const use = () => screen.getByRole("button", { name: "예약 사용" });
const previewed = (wire: RunWire, preview: SchedulePreviewed) =>
  act(async () => wire.reply("runtime.schedule_preview", preview));
/** Opens the window from the menu of the row, with the first answer in it. */
async function openReview(wire: RunWire, preview = PREVIEW) {
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "nightly 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "예약 사용…" }));
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(1));
  await previewed(wire, preview);
  return review();
}
const refuse = (wire: RunWire, code: string, detail?: unknown) =>
  act(async () =>
    wire.deliver({ type: "response", id: wire.request("runtime.schedule_use", -1).id, error: { code, detail } }),
  );

test("a saved personal schedule is reviewed at once, and [닫기] leaves it off", async () => {
  const wire = scheduleWire();
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "nightly 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "수정" }));
  await userEvent.type(await screen.findByRole("textbox", { name: "시간대" }), "Asia/Seoul");
  await userEvent.click(screen.getByRole("button", { name: "저장" }));
  await waitFor(() => expect(wire.requests("runtime.define")).toHaveLength(1));
  const params = wire.request("runtime.define").params as { def: Definition["def"] };
  await act(async () => wire.reply("runtime.define", { rev: "2", definition: { source: "thisPc", def: params.def } }));

  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(1));
  expect(wire.request("runtime.schedule_preview").params).toEqual({ id: "nightly" });
  await previewed(wire, PREVIEW);
  expect(screen.getAllByRole("dialog")).toEqual([await review()]);
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(wire.requests("runtime.schedule_use")).toHaveLength(0);
  expect(await list().findByText("개인 · 이 PC · 작업 build · 사용 안 함")).toBeVisible();
});

test("the keyboard alone opens the window and confirms what it shows", async () => {
  const wire = scheduleWire();
  await show(wire);
  (await list().findByRole("button", { name: "nightly 더 보기" })).focus();
  await userEvent.keyboard("{Enter}");
  const item = await screen.findByRole("menuitem", { name: "예약 사용…" });
  for (let step = 0; step < 6 && document.activeElement !== item; step++) await userEvent.keyboard("{ArrowDown}");
  expect(item).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(1));
  // Nothing can be confirmed before there is something to read.
  expect(use()).toBeDisabled();
  await previewed(wire, PREVIEW);
  expect(screen.getByRole("button", { name: "닫기" })).toHaveFocus();
  await userEvent.tab();
  expect(use()).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await waitFor(() => expect(wire.requests("runtime.schedule_use")).toHaveLength(1));
  expect(wire.request("runtime.schedule_use").params).toEqual({ id: "nightly", digest: "digest-1" });
  await act(async () => wire.reply("runtime.schedule_use", { rev: "3" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

/** Every value of an object, names of its environment included. */
function leaves(value: unknown): string[] {
  if (Array.isArray(value)) return value.flatMap(leaves);
  if (value && typeof value === "object")
    return Object.entries(value).flatMap(([key, item]) =>
      key === "env" ? Object.entries(item as object).map(([name, text]) => `${name}=${text}`) : leaves(item),
    );
  return value === null ? [] : [String(value)];
}
/** How the window writes the values that it does not show as they are. */
const WORDS: Record<string, string> = {
  runOnce: "한 번 실행",
  onFailure: "실패하면 재시작",
  task: "작업",
  service: "서비스",
  "postgres \u202e-D data\u00a0dir": "postgres \\u202E-D data\\u00A0dir",
};

test("the window shows every value of the schedule and its steps, whole and in order", async () => {
  const wire = scheduleWire();
  const dialog = await openReview(wire, FAR);
  const text = dialog.textContent!;
  for (const value of leaves([FAR.schedule, FAR.steps]).filter((value) => value !== "linux"))
    expect(text).toContain(WORDS[value] ?? value);

  const steps = within(within(dialog).getByRole("region", { name: "실행 순서" }));
  expect(steps.getAllByRole("heading", { level: 4 }).map((heading) => heading.textContent)).toEqual([
    "작업 · prepare",
    "서비스 · database",
    "작업 · build",
  ]);
  for (const line of ["실패하면 재시작 · 간격 7초", "61초 동안 3회", "5434, 5435", "22초"])
    expect(steps.getByText(line)).toBeVisible();
  // A name with a comma stays one name.
  expect(steps.getByText("fetch, all").tagName).toBe("LI");
  expect(steps.getByText(LONG).tagName).toBe("PRE");
  // The clock of the times is not that of the schedule.
  for (const day of [25, 26, 27])
    expect(within(dialog).getByText(`다음 12월 ${day}일 09:00 (이 PC 시각)`)).toBeVisible();
  const terms = within(dialog)
    .getAllByRole("term")
    .map((term) => term.textContent);
  expect(terms.slice(0, 2)).toEqual(["예약", "예약한 작업"]);
  expect(terms.slice(-3)).toEqual(["주기", "시간대", "놓친 예약"]);
  for (const line of [
    "Devbox가 꺼져 있거나 PC가 절전이던 동안 지난 예약에 적용합니다.",
    "여기 적힌 내용이 바뀌면 실행하지 않고 알립니다. 명령이 부르는 파일의 내용, 비밀 값, 셸 환경 변수, 이 PC의 시간대가 바뀌는 것은 확인하지 않습니다. 이미 실행 중인 선행 서비스는 다시 시작하지 않고 그대로 씁니다.",
  ])
    expect(within(dialog).getByText(line)).toBeVisible();
});

const own = new Intl.DateTimeFormat().resolvedOptions().timeZone;
test.each([
  ["without a time zone of its own", null, "이 PC의 시간대"],
  ["in the time zone of this PC", own, own],
])("a schedule %s has one clock", async (_, tz, shown) => {
  const dialog = await openReview(scheduleWire(), { ...PREVIEW, schedule: { ...PREVIEW.schedule, tz } });
  expect(within(dialog).getByText(shown)).toBeVisible();
  expect(within(dialog).getByText("다음 12월 25일 09:00")).toBeVisible();
});

test("a schedule without a next time says so on a line of its own", async () => {
  const dialog = await openReview(scheduleWire(), { ...PREVIEW, nextMs: [] });
  expect(within(dialog).getByText("다음 없음")).toBeVisible();
});

const soon = { timeout: 5_000 };
const at = (day: number, hour: number, minute: number) => vi.setSystemTime(new Date(2026, 11, day, hour, minute));

test("a time that comes while the window is open is no longer the next one", async () => {
  const wire = scheduleWire();
  await openReview(wire);
  at(25, 9, 0);
  await waitFor(() => expect(screen.queryByText("다음 12월 25일 09:00")).toBeNull(), soon);
  expect(screen.getByText("다음 12월 26일 09:00")).toBeVisible();
  expect(wire.requests("runtime.schedule_preview")).toHaveLength(1);
});

test("once all the times have come, the next ones are read behind the same content", async () => {
  const wire = scheduleWire();
  await openReview(wire);
  use().focus();
  at(27, 9, 1);
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(2), soon);
  expect(screen.getByText("pnpm build")).toBeVisible();
  expect(screen.getByText("여기 적은 시각이 모두 지났습니다.")).toBeVisible();
  const nextMs = [28, 29, 30].map((day) => new Date(2026, 11, day, 9, 0).getTime());
  await previewed(wire, { ...PREVIEW, nextMs });
  expect(screen.getByText("다음 12월 28일 09:00")).toBeVisible();
  expect(screen.queryByText("그사이 내용이 바뀌었습니다. 다시 확인해 주세요.")).toBeNull();
  // It is the same content, so the user stays where he was.
  expect(use()).toHaveFocus();
});

test("other content that comes with the next times does not take the place of what is read", async () => {
  const wire = scheduleWire();
  await openReview(wire);
  use().focus();
  at(27, 9, 1);
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(2), soon);
  const steps = PREVIEW.steps.map((step) =>
    step.kind !== "schedule" && step.id === "build" ? { ...step, command: "pnpm build --prod" } : step,
  );
  const nextMs = [new Date(2026, 11, 28, 9, 0).getTime()];
  await previewed(wire, { ...PREVIEW, digest: "digest-2", steps, nextMs });
  expect(screen.getByText("pnpm build")).toBeVisible();
  expect(screen.queryByText("pnpm build --prod")).toBeNull();
  // The press names what was read; the daemon refuses it, and only then the new content comes.
  await userEvent.click(use());
  await waitFor(() => expect(wire.requests("runtime.schedule_use")).toHaveLength(1));
  expect(wire.request("runtime.schedule_use").params).toEqual({ id: "nightly", digest: "digest-1" });
  await refuse(wire, "runtime.schedule_changed", { id: "nightly" });
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(3));
});

test("times that were past when they came are not read over and over", async () => {
  const wire = scheduleWire();
  at(28, 12, 0);
  await openReview(wire);
  expect(screen.getByText("여기 적은 시각이 모두 지났습니다.")).toBeVisible();
  await new Promise((done) => setTimeout(done, 2_500));
  expect(wire.requests("runtime.schedule_preview")).toHaveLength(1);
});

test("a schedule that is gone says so and can only be closed", async () => {
  const wire = scheduleWire();
  await openReview(wire);
  const reads = wire.requests("runtime.overview").length;
  await userEvent.click(use());
  await waitFor(() => expect(wire.requests("runtime.schedule_use")).toHaveLength(1));
  await refuse(wire, "runtime.schedule_changed", { id: "nightly" });
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(2));
  wire.personal = [];
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("runtime.schedule_preview", -1).id,
      error: { code: "runtime.def_invalid", detail: { id: "nightly", reason: "definition not found" } },
    }),
  );
  const dialog = within(await review());
  expect(await dialog.findByRole("alert")).toHaveTextContent("그사이 없어진 예약입니다. 목록을 다시 읽었습니다.");
  expect(dialog.queryByText("그사이 내용이 바뀌었습니다. 다시 확인해 주세요.")).toBeNull();
  expect(dialog.getAllByRole("button")).toEqual([dialog.getByRole("button", { name: "닫기" })]);
  expect(dialog.getByRole("button", { name: "닫기" })).toHaveFocus();
  await waitFor(() => expect(wire.requests("runtime.overview").length).toBeGreaterThan(reads));
  await userEvent.click(dialog.getByRole("button", { name: "닫기" }));
  await waitFor(() => expect(list().queryByRole("button", { name: "nightly 더 보기" })).toBeNull(), soon);
});

test("a changed schedule shows the policy it has now", async () => {
  const wire = scheduleWire("changed");
  await show(wire);
  expect(await list().findByText("개인 · 이 PC · 작업 build · 내용이 바뀌어 실행하지 않음 · 최근 없음")).toBeVisible();
  await userEvent.click(list().getByRole("button", { name: "nightly 확인하기" }));
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(1));
  const steps = PREVIEW.steps.map((step) => (step.kind === "service" ? { ...step, restart: "always" as const } : step));
  await previewed(wire, { ...PREVIEW, state: "changed", steps });
  expect(await screen.findByText("항상 재시작 · 간격 7초")).toBeVisible();
});

test("content that changed while it was read is shown anew and needs another press", async () => {
  const wire = scheduleWire();
  await openReview(wire);
  await userEvent.dblClick(use());
  await waitFor(() => expect(wire.requests("runtime.schedule_use")).toHaveLength(1));
  await refuse(wire, "runtime.schedule_changed", { id: "nightly" });
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(2));
  // The old content is gone, and nothing can be pressed until the new one is there.
  expect(screen.queryByText("pnpm build")).toBeNull();
  expect(use()).toBeDisabled();
  const steps = PREVIEW.steps.map((step) =>
    step.kind !== "schedule" && step.id === "build" ? { ...step, command: "pnpm build --prod" } : step,
  );
  await previewed(wire, { ...PREVIEW, digest: "digest-2", steps });
  expect(screen.getByText("그사이 내용이 바뀌었습니다. 다시 확인해 주세요.")).toBeVisible();
  expect(screen.getByText("pnpm build --prod")).toBeVisible();
  expect(wire.requests("runtime.schedule_use")).toHaveLength(1);
  // The key that confirmed is not on the button any more.
  expect(screen.getByRole("button", { name: "닫기" })).toHaveFocus();
  await userEvent.click(use());
  await waitFor(() => expect(wire.requests("runtime.schedule_use")).toHaveLength(2));
  expect(wire.request("runtime.schedule_use", 1).params).toEqual({ id: "nightly", digest: "digest-2" });
});

test("a change that only the list learns of leaves the window and its digest as they were read", async () => {
  const wire = scheduleWire();
  await openReview(wire);
  await act(async () => wire.changed("9"));
  expect(wire.requests("runtime.schedule_preview")).toHaveLength(1);
  await userEvent.click(use());
  await waitFor(() => expect(wire.requests("runtime.schedule_use")).toHaveLength(1));
  expect(wire.request("runtime.schedule_use").params).toMatchObject({ digest: "digest-1" });
});

test("a confirmation cut off by a disconnect is sent once and the window stays", async () => {
  const wire = scheduleWire();
  await openReview(wire);
  await userEvent.click(use());
  await waitFor(() => expect(wire.requests("runtime.schedule_use")).toHaveLength(1));
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(within(await review()).getByRole("alert")).toHaveTextContent("연결이 끊겨");
  expect(screen.getByText("pnpm build")).toBeVisible();
  expect(wire.requests("runtime.schedule_use")).toHaveLength(1);
});

test("a preview that cannot be read says so and is read again on request", async () => {
  const wire = scheduleWire();
  await show(wire);
  await userEvent.click(await list().findByRole("button", { name: "nightly 더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "예약 사용…" }));
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(1));
  await act(async () => wire.fail("runtime.schedule_preview"));
  expect(use()).toBeDisabled();
  await userEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("runtime.schedule_preview")).toHaveLength(2));
  await previewed(wire, PREVIEW);
  expect(use()).toBeEnabled();
});

const scheduleRow = (owner: RunOwner, schedule: Partial<NonNullable<OverviewRow["schedule"]>>): OverviewRow => ({
  owner,
  group: "schedule",
  id: "nightly",
  definition: { state: "known", source: "thisPc", needsApproval: false },
  others: [],
  otherCount: 0,
  schedule: { task: "build", cron: "0 9 * * *", ...schedule },
});
const nextMs = new Date(2026, 11, 25, 9, 0).getTime();

test.each([
  [
    "every second",
    { consent: "on", cron: "* * * * * *", nextMs: nextMs + 3000 },
    "작업 build · 다음 12월 25일 09:00:03 · 최근 없음",
    "미실행",
  ],
  ["off", { consent: "off" }, "작업 build · 사용 안 함", "미실행"],
  [
    "on",
    { consent: "on", nextMs, last: { atMs: 1, result: "succeeded" } },
    "작업 build · 다음 12월 25일 09:00 · 최근 성공",
    "성공",
  ],
  [
    "changed",
    { consent: "changed", last: { atMs: 1, result: "skippedTrust" } },
    "작업 build · 내용이 바뀌어 실행하지 않음 · 최근 내용이 바뀌어 건너뜀",
    "내용이 바뀌어 건너뜀",
  ],
  [
    "cut short",
    { consent: "on", nextMs, last: { atMs: 1, result: "unknown" } },
    "작업 build · 다음 12월 25일 09:00 · 최근 실행 여부를 알 수 없음 · 저절로 다시 실행하지 않습니다.",
    "실행 여부를 알 수 없음",
  ],
] as const)("the row of a personal schedule that is %s", async (_, schedule, line, dot) => {
  const wire = scheduleWire();
  wire.rows = [scheduleRow(personal, schedule)];
  await show(wire);
  expect(await list().findByText(`개인 · 이 PC · ${line}`)).toBeVisible();
  expect(list().getByRole("img", { name: dot })).toBeInTheDocument();
  expect(list().queryAllByRole("button", { name: "nightly 확인하기" })).toHaveLength(
    schedule.consent === "changed" ? 1 : 0,
  );
});

test("the schedule of a project keeps its approval and has nothing to confirm here", async () => {
  useCurrentProject.setState({ id: "p", unlinked: false });
  const wire = scheduleWire();
  wire.rows = [scheduleRow({ kind: "project", id: "p" }, { last: { atMs: 1, result: "skippedTrust" } })];
  await show(wire);
  expect(await list().findByText("이 PC · 작업 build · 다음 없음 · 최근 승인 필요로 건너뜀")).toBeVisible();
  expect(list().queryByRole("button", { name: "nightly 확인하기" })).toBeNull();
  await userEvent.click(list().getByRole("button", { name: "nightly 더 보기" }));
  expect(await screen.findByRole("menuitem", { name: "수정" })).toBeVisible();
  expect(screen.queryByRole("menuitem", { name: "예약 사용…" })).toBeNull();
});

test("review distinguishes three upcoming seconds for a six-field cron", async () => {
  const preview = {
    ...PREVIEW,
    schedule: { ...PREVIEW.schedule, cron: "* * * * * *" },
    nextMs: [1, 2, 3].map((s) => PREVIEW.nextMs[0]! + s * 1000),
  };
  const dialog = await openReview(scheduleWire(), preview);
  for (const second of ["01", "02", "03"]) expect(dialog).toHaveTextContent(`09:00:${second}`);
});

test("review refuses a literal and secret sharing a name", async () => {
  const preview = structuredClone(PREVIEW);
  const step = preview.steps[0]!;
  if (step.kind === "task") step.secrets = ["MODE"];
  const dialog = await openReview(scheduleWire(), preview);
  expect(use()).toBeDisabled();
  expect(dialog).toHaveTextContent("MODE");
});
