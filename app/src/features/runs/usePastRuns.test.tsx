import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { Run, RunOwner } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { PastRunPicker } from "./PastRunPicker";
import { RunWire, runFixture } from "./test-wire";
import { usePastRuns } from "./usePastRuns";

let hidden = false;
let latest: ReturnType<typeof usePastRuns>;

beforeEach(() => {
  vi.useFakeTimers();
  hidden = false;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => (hidden ? "hidden" : "visible"));
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function wait(ms = 1) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

const run = (n: number, defId = "web"): Run => ({
  ...runFixture,
  id: `${defId}-${String(n).padStart(5, "0")}`,
  defId,
  state: "exited",
  startedMs: n,
});
/** Newest first, as the daemon answers. */
const runs = (from: number, to: number, defId = "web") =>
  Array.from({ length: to - from + 1 }, (_, i) => run(to - i, defId));
const ids = () => latest.runs.map((item) => item.id);

function Screen({ owner }: { owner: RunOwner }) {
  latest = usePastRuns(owner, "web");
  return null;
}
async function mount(history: Run[], owner: RunOwner = { kind: "project", id: "p" }) {
  const wire = new RunWire();
  wire.history = history;
  render(
    <RpcProvider client={wire.client}>
      <Screen owner={owner} />
    </RpcProvider>,
  );
  await loaded();
  return wire;
}
/** The connection, then the first page. */
async function loaded() {
  await wait();
  await wait();
}
async function more() {
  await act(async () => latest.loadMore());
  await wait();
}
async function changed(wire: RunWire, rev: string) {
  await act(async () => wire.changed(rev));
  await wait();
}
async function setHidden(value: boolean) {
  await act(async () => {
    hidden = value;
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await wait();
}
const params = (wire: RunWire) => wire.requests("runtime.runs").map((item) => item.params);

test("다른 정의의 실행 5,000개 뒤에 있는 실행 130개가 100개와 30개로 온다", async () => {
  const wire = await mount([...runs(1001, 6000, "api"), ...runs(1, 130)]);
  expect(latest.runs).toHaveLength(100);
  expect(latest.more).toBe(true);
  await more();
  expect(ids()).toEqual(runs(1, 130).map((item) => item.id));
  expect(latest.more).toBe(false);
  expect(params(wire)).toMatchObject([
    { projectId: "p", defId: "web", limit: 100, cursor: { at: "newest" } },
    { projectId: "p", defId: "web", limit: 100, cursor: { at: "after", id: "web-00031" } },
  ]);
});

test("개인 작업의 지난 실행은 프로젝트 없이 소유자로 읽는다", async () => {
  const wire = await mount(runs(1, 130), { kind: "personal" });
  await more();
  expect(latest.runs).toHaveLength(130);
  expect(params(wire)).toMatchObject([
    { owner: { kind: "personal" }, projectId: null, defId: "web", cursor: { at: "newest" } },
    { owner: { kind: "personal" }, projectId: null, defId: "web", cursor: { at: "after", id: "web-00031" } },
  ]);
});

test("뒤쪽의 실행을 다시 시작하면 첫 쪽만 다시 읽고 맨 위에 한 번 있다", async () => {
  const wire = await mount(runs(1, 130));
  await more();
  const restarted = { ...run(5), startedMs: 500, state: "running" as const };
  wire.history = [restarted, ...runs(1, 130).filter((item) => item.id !== restarted.id)];
  const before = params(wire).length;
  await changed(wire, "2");
  expect(params(wire)).toHaveLength(before + 1);
  expect(params(wire).at(-1)).toMatchObject({ cursor: { at: "newest" } });
  expect(ids()).toEqual(wire.history.map((item) => item.id));
});

test.each([
  [150, 100],
  [30, 160],
])("숨긴 사이 %i개가 생기면 다시 보였을 때 %i개다", async (added, shown) => {
  const wire = await mount(runs(1, 130));
  await more();
  await setHidden(true);
  wire.history = runs(1, 130 + added);
  const before = params(wire).length;
  await changed(wire, "2");
  expect(params(wire)).toHaveLength(before);
  await setHidden(false);
  expect(params(wire)).toHaveLength(before + 1);
  expect(ids()).toEqual(wire.history.slice(0, shown).map((item) => item.id));
  expect(latest.more).toBe(shown < wire.history.length);
  while (latest.more) await more();
  expect(ids()).toEqual(wire.history.map((item) => item.id));
});

test("다음 쪽을 기다리는 동안 다시 읽은 첫 쪽이 같으면 그 답을 버리지 않는다", async () => {
  const wire = await mount(runs(1, 130));
  const deliver = wire.deliver.bind(wire);
  const held: unknown[] = [];
  wire.deliver = (message: unknown) => {
    const items = (message as { result?: { items?: Run[] } }).result?.items;
    if (items?.length === 30) held.push(message);
    else deliver(message);
  };
  await act(async () => latest.loadMore());
  await wait();
  // The same runs again, one of them in another state: a new answer with the same next page.
  wire.history = [{ ...run(130), state: "failed" }, ...runs(1, 129)];
  await changed(wire, "2");
  expect(latest.runs[0]?.state).toBe("failed");
  await act(async () => deliver(held[0]));
  await wait();
  expect(latest.runs).toHaveLength(130);
});

test("상자는 고른 값과 초점을 지키고 [이전 실행 더 보기]로 이어 읽는다", async () => {
  const wire = new RunWire();
  wire.history = runs(1, 130);
  render(
    <RpcProvider client={wire.client}>
      <PastRunPicker owner={{ kind: "project", id: "p" }} defId="web" value={run(100).id} onPick={vi.fn()} />
    </RpcProvider>,
  );
  await loaded();
  const select = screen.getByRole("combobox", { name: "지난 실행" });
  expect(screen.getByText("최근 것부터 100개")).toBeVisible();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "이전 실행 더 보기" })));
  await wait();
  expect(screen.getByText("최근 것부터 130개")).toBeVisible();
  expect(screen.queryByRole("button", { name: "이전 실행 더 보기" })).toBeNull();
  select.focus();
  wire.history = [{ ...run(1), startedMs: 900 }, ...runs(2, 130)];
  await changed(wire, "2");
  expect(screen.getByRole("combobox", { name: "지난 실행" })).toBe(select);
  expect(select).toHaveValue(run(100).id);
  expect(document.activeElement).toBe(select);
});

test("다음 쪽을 읽지 못하면 그렇게 적고 다시 읽는다", async () => {
  const wire = new RunWire();
  wire.history = runs(1, 130);
  render(
    <RpcProvider client={wire.client}>
      <PastRunPicker
        owner={{ kind: "project", id: "p" }}
        defId="web"
        value={run(100).id}
        shown={run(100)}
        onPick={vi.fn()}
      />
    </RpcProvider>,
  );
  await loaded();
  wire.historyFails = true;
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "이전 실행 더 보기" })));
  await wait();
  expect(screen.getByRole("alert")).toHaveTextContent("지난 실행 목록을 불러오지 못했습니다.");
  wire.historyFails = false;
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "다시 불러오기" })));
  await wait();
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByText("최근 것부터 130개")).toBeVisible();
});

test("읽은 쪽보다 오래된 보고 있는 실행은 개수에 넣지 않는다", async () => {
  const wire = new RunWire();
  wire.history = runs(1, 130);
  render(
    <RpcProvider client={wire.client}>
      <PastRunPicker
        owner={{ kind: "project", id: "p" }}
        defId="web"
        value={run(1).id}
        shown={run(1)}
        onPick={vi.fn()}
      />
    </RpcProvider>,
  );
  await loaded();
  expect(screen.getAllByRole("option")).toHaveLength(101);
  expect(screen.getByText("최근 것부터 100개")).toBeVisible();
});

test("마지막 쪽이 오면 사라지는 [이전 실행 더 보기]의 초점이 상자로 간다", async () => {
  const wire = new RunWire();
  wire.history = runs(1, 130);
  render(
    <RpcProvider client={wire.client}>
      <PastRunPicker owner={{ kind: "project", id: "p" }} defId="web" value={run(100).id} onPick={vi.fn()} />
    </RpcProvider>,
  );
  await loaded();
  const button = screen.getByRole("button", { name: "이전 실행 더 보기" });
  button.focus();
  await act(async () => fireEvent.click(button));
  await wait();
  expect(button).not.toBeInTheDocument();
  expect(document.activeElement).toBe(screen.getByRole("combobox", { name: "지난 실행" }));
});
