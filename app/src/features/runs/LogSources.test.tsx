import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import type { LogSource } from "../../rpc/gen/rpc";
import { useTopicInvalidation } from "../../rpc/query";
import { RpcProvider } from "../../rpc/RpcProvider";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { ProjectWire } from "../projects/test-wire";
import { LogSources } from "./LogSources";
import { RunWire, runFixture, serviceDefinition } from "./test-wire";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

async function advance(ms = 1) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

function OtherHistory() {
  useTopicInvalidation(
    "runtime.changed",
    [1, 20, 100].map((limit) => ["runtime.runs", { limit }]),
  );
  return null;
}

const toggle = () => fireEvent.click(screen.getByRole("button", { name: "소스 추가" }));
const submit = () => screen.getByRole<HTMLButtonElement>("button", { name: "추가" });
const change = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const newer = { ...runFixture, id: "new-run", defId: "worker" };
const projectOwner = (id?: string) => (id === undefined ? undefined : ({ kind: "project", id } as const));

async function setup(projectId?: string, shared = true) {
  const wire = new RunWire();
  wire.runs = [];
  wire.history = [runFixture];
  const onAdd = vi.fn();
  let qc!: QueryClient;
  function Cache() {
    qc = useQueryClient();
    return null;
  }
  const page = (show: boolean, id?: string, sources: LogSource[] = []) => (
    <RpcProvider client={wire.client}>
      <Cache />
      {shared && <OtherHistory />}
      {show && <LogSources owner={projectOwner(id)} sources={sources} onAdd={onAdd} onRemove={vi.fn()} />}
    </RpcProvider>
  );
  const view = render(page(true, projectId));
  await advance();
  expect(wire.requests("runtime.runs")).toHaveLength(0);
  toggle();
  await advance();
  expect(wire.request("runtime.runs").params).toEqual({ projectId: projectId ?? null, limit: 30 });
  expect(screen.getByRole("option", { name: /web/ })).toHaveValue(runFixture.id);
  return {
    wire,
    qc,
    onAdd,
    show: (open: boolean, id?: string, sources?: LogSource[]) => view.rerender(page(open, id, sources)),
  };
}

test.each(["revisit", "active", "closed"])(
  "the last 30 runs refresh once on %s with shared history filters",
  async (mode) => {
    const { wire, show } = await setup(mode === "active" ? undefined : "p");
    if (mode === "revisit") show(false);
    if (mode === "closed") toggle();
    wire.history = [newer, runFixture];
    act(() => wire.changed("2"));
    await advance(5000);
    if (mode !== "active") {
      if (mode === "revisit") {
        show(true, "p");
        await advance();
      }
      expect(wire.requests("runtime.runs")).toHaveLength(1);
      toggle();
      await advance();
    }
    expect(screen.getByRole("option", { name: /worker/ })).toHaveValue(newer.id);
    act(() => wire.changed("2"));
    await advance(5000);
    expect(wire.requests("runtime.runs")).toHaveLength(2);
    expect(wire.sent.filter((m) => m.type === "subscribe")).toHaveLength(1);
  },
);

test("revisiting with no other subscriptions recovers a change missed during the five-second gap", async () => {
  const { wire, show } = await setup("p", false);
  show(false);
  wire.history = [newer];
  wire.rev = "2";
  await advance(5000);
  show(true, "p");
  await advance();
  expect(wire.requests("runtime.runs")).toHaveLength(1);
  toggle();
  await advance();
  expect(screen.getByRole("option", { name: /worker/ })).toHaveValue(newer.id);
  expect(wire.requests("runtime.runs")).toHaveLength(2);
});

test("a late reply from before a change cannot replace the reopened list", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <OtherHistory />
      <LogSources sources={[]} onAdd={vi.fn()} onRemove={vi.fn()} />
    </RpcProvider>,
  );
  await advance();
  toggle();
  const first = wire.request("runtime.runs");
  toggle();
  const subId = wire.sent.find((m) => m.type === "subscribe")!.id;
  act(() => wire.deliver({ type: "event", subId, rev: "2", payload: { projectId: "p", rev: "2" } }));
  await advance();
  expect(wire.requests("runtime.runs")).toHaveLength(1);
  toggle();
  await advance();
  expect(wire.requests("runtime.runs")).toHaveLength(2);
  wire.reply("runtime.runs", { rev: "2", items: [newer] });
  wire.deliver({ type: "response", id: first.id, result: { rev: "1", items: [runFixture] } });
  await advance();
  expect(screen.getByRole("option", { name: /worker/ })).toHaveValue(newer.id);
  expect(screen.queryByRole("option", { name: /web/ })).toBeNull();
});

test.each(["replaced", "empty"])(
  "a run missing after reconnect stays cleared when it returns (%s list)",
  async (list) => {
    const { wire, onAdd } = await setup("p");
    change("실행 선택", runFixture.id);
    wire.rev = "2";
    wire.history = list === "empty" ? [] : [newer];
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await advance();
    expect(wire.requests("runtime.runs")).toHaveLength(2);
    fireEvent.submit(submit().form!);
    expect(onAdd).not.toHaveBeenCalled();
    expect(screen.getByLabelText("소스 경로 또는 ID")).toHaveValue("");
    expect(submit()).toBeDisabled();
    wire.history = [runFixture];
    wire.rev = "3";
    const subId = wire.sent.filter((m) => m.type === "subscribe").at(-1)!.id;
    act(() => wire.deliver({ type: "event", subId, rev: "3", payload: { projectId: "p", rev: "3" } }));
    await advance();
    expect(wire.requests("runtime.runs")).toHaveLength(3);
    expect(screen.getByRole("option", { name: /web/ })).toHaveValue(runFixture.id);
    expect(screen.getByLabelText("실행 선택")).toHaveValue("");
    expect(submit()).toBeDisabled();
  },
);

test("changing projects clears a previous choice even when returning to its cached list", async () => {
  const { wire, show, onAdd } = await setup("p");
  change("실행 선택", runFixture.id);
  wire.history = [{ ...newer, projectId: "q" }];
  show(true, "q");
  expect(submit()).toBeDisabled();
  await advance();
  expect(screen.getByLabelText("실행 선택")).toHaveValue("");
  show(true, "p");
  fireEvent.submit(submit().form!);
  expect(onAdd).not.toHaveBeenCalled();
});

test("a five-second container poll drops the missing choice before another log stream can open", async () => {
  const wire = new RunWire();
  resetWorkbench();
  // The run list is another section's: the choice must read the containers itself.
  renderSection(<></>, { client: wire.client });
  act(() => void openTarget({ kind: "run", id: runFixture.id }));
  await advance();
  // The router has mounted the pane. Its import runs outside the fake clock.
  await act(async () => vi.dynamicImportSettled());
  await advance();
  const opened = wire.requests("logs.open").length;
  expect(opened).toBeGreaterThan(0);
  toggle();
  change("소스 종류", "container");
  await advance();
  const old = wire.containers[0]!;
  change("컨테이너 선택", old.id);
  expect(screen.getByLabelText("컨테이너 선택")).toHaveValue(old.id);
  expect(submit()).toBeEnabled();
  expect(wire.requests("runtime.containers")).toHaveLength(1);
  wire.containers = [{ ...old, id: "b".repeat(64), name: "replacement" }];
  await advance(5000);
  expect(wire.requests("runtime.containers")).toHaveLength(2);
  expect(screen.getByRole("option", { name: /replacement/ })).toBeVisible();
  expect(screen.getByLabelText("컨테이너 선택")).toHaveValue("");
  fireEvent.submit(submit().form!);
  await advance();
  expect(wire.requests("logs.open")).toHaveLength(opened);
  expect(submit()).toBeDisabled();
  expect(screen.getByLabelText("소스 경로 또는 ID")).toHaveValue("");
  wire.containers = [];
  await advance(5000);
  expect(screen.queryByLabelText("컨테이너 선택")).toBeNull();
  wire.containers = [old];
  await advance(5000);
  expect(screen.getByLabelText("컨테이너 선택")).toHaveValue("");
  expect(submit()).toBeDisabled();
});

test("a personal run is offered as one's own", async () => {
  const { wire } = await setup();
  wire.history = [{ ...newer, projectId: null }, runFixture];
  act(() => wire.changed("2"));
  await advance(5000);
  expect(screen.getByRole("option", { name: /worker/ })).toHaveTextContent(/^개인 · worker · /);
});

test.each(["run", "container"])("a %s removed just before submit cannot bypass the pending render", async (kind) => {
  const { wire, qc, onAdd } = await setup();
  if (kind === "run") {
    change("실행 선택", runFixture.id);
    qc.setQueryData(["runtime.runs", { projectId: null, limit: 30 }], { rev: "2", items: [] });
  } else {
    change("소스 종류", "container");
    await advance();
    change("컨테이너 선택", wire.containers[0]!.id);
    qc.setQueryData(["runtime.containers", {}], { available: true, projectsUnavailable: false, items: [] });
  }
  expect(submit()).toBeEnabled();
  fireEvent.submit(submit().form!);
  expect(onAdd).not.toHaveBeenCalled();
  await advance();
  expect(submit()).toBeDisabled();
});

test("a typed container ID remains usable after the matching option is gone", async () => {
  const { wire, onAdd } = await setup();
  change("소스 종류", "container");
  await advance();
  const id = wire.containers[0]!.id;
  change("소스 경로 또는 ID", id);
  wire.containers = [];
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await advance();
  expect(screen.queryByLabelText("컨테이너 선택")).toBeNull();
  expect(screen.getByLabelText("소스 경로 또는 ID")).toHaveValue(id);
  fireEvent.click(submit());
  expect(onAdd).toHaveBeenCalledExactlyOnceWith({ kind: "container", id });
});

test.each(["retained", "manual", "container", "file"])("preserves %s input across a refresh", async (mode) => {
  const { wire, onAdd } = await setup("p");
  const id = mode === "container" ? wire.containers[0]!.id : mode === "file" ? "/owned/test.log" : runFixture.id;
  if (mode === "container" || mode === "file") change("소스 종류", mode);
  await advance();
  if (mode === "retained") change("실행 선택", id);
  else if (mode === "container") change("컨테이너 선택", id);
  else change("소스 경로 또는 ID", id);
  wire.rev = "2";
  wire.history = mode === "retained" ? [newer, runFixture] : [newer];
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await advance();
  if (mode === "manual" || mode === "file") expect(screen.getByLabelText("소스 경로 또는 ID")).toHaveValue(id);
  fireEvent.click(submit());
  expect(onAdd).toHaveBeenCalledExactlyOnceWith(
    mode === "container" ? { kind: mode, id } : mode === "file" ? { kind: mode, path: id } : { kind: "run", runId: id },
  );
});

test("a form opened before the eighth source is added still respects the limit", async () => {
  const { show, onAdd } = await setup("p");
  change("실행 선택", runFixture.id);
  show(
    true,
    "p",
    Array.from({ length: 8 }, (_, i) => ({ kind: "run", runId: String(i) })),
  );
  fireEvent.submit(submit().form!);
  expect(onAdd).not.toHaveBeenCalled();
  expect(submit()).toBeDisabled();
});

const live = { ...runFixture, id: "old-live", defId: "server", startedMs: 0 };
const recent = Array.from({ length: 30 }, (_, i) => ({
  ...runFixture,
  id: `done-${i}`,
  defId: "job",
  state: "exited" as const,
  startedMs: 1000 - i,
}));
const offered = () =>
  within(screen.getByLabelText("실행 선택"))
    .getAllByRole<HTMLOptionElement>("option")
    .map((option) => option.value)
    .filter(Boolean);

test("실행 중인 것이 먼저이고 그 정의의 다른 실행도 고르며 예약 행은 없다", async () => {
  const wire = new RunWire();
  // One service row with its second live run in `others`, and a schedule row without a run.
  wire.defs = [
    { source: "thisPc", def: { ...serviceDefinition.def, id: "server" } as typeof serviceDefinition.def },
    {
      source: "thisPc",
      def: { kind: "schedule", id: "nightly", task: "job", cron: "0 0 * * *", tz: null, missed: "skip" },
    },
  ];
  wire.runs = [live, { ...live, id: "other-live" }];
  wire.history = Array.from({ length: 200 }, (_, i) => ({ ...recent[0]!, id: `done-${i}`, startedMs: 1000 - i }));
  const onAdd = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <LogSources sources={[]} onAdd={onAdd} onRemove={vi.fn()} />
    </RpcProvider>,
  );
  await advance(5000);
  expect(wire.requests("runtime.overview")).toHaveLength(0);
  expect(wire.requests("runtime.runs")).toHaveLength(0);
  toggle();
  await advance();
  expect(wire.request("runtime.overview").params).toEqual({
    scope: { kind: "all" },
    text: null,
    kinds: [],
    states: ["live"],
    cursor: null,
  });
  expect(offered().slice(0, 3)).toEqual(["old-live", "other-live", "done-0"]);
  expect(offered()).toHaveLength(32);
  change("실행 선택", "old-live");
  fireEvent.click(submit());
  expect(onAdd).toHaveBeenCalledExactlyOnceWith({ kind: "run", runId: "old-live" });
});

test("beside a personal run only personal ones are offered", async () => {
  const wire = new RunWire();
  const mine = { ...live, projectId: null };
  wire.rows = [
    {
      owner: { kind: "personal" },
      group: "service",
      id: mine.defId,
      definition: { state: "known", source: "thisPc", needsApproval: false },
      run: { run: mine },
      others: [],
      otherCount: 0,
    },
  ];
  wire.history = [{ ...newer, projectId: null }];
  render(
    <RpcProvider client={wire.client}>
      <LogSources owner={{ kind: "personal" }} sources={[]} onAdd={vi.fn()} onRemove={vi.fn()} />
    </RpcProvider>,
  );
  await advance();
  toggle();
  await advance();
  expect(wire.request("runtime.runs").params).toEqual({ owner: { kind: "personal" }, projectId: null, limit: 30 });
  expect(wire.request("runtime.overview").params).toMatchObject({ scope: { kind: "unlinked" }, states: ["live"] });
  expect(offered()).toEqual([mine.id, newer.id]);
  expect(screen.getByRole("option", { name: /^worker · / })).toBeVisible();
});

test("전체에서는 프로젝트 이름을 함께 적는다", async () => {
  const wire = new RunWire();
  wire.projects = [{ id: "p", name: "gamma", path: "/fixture/p", favorite: false, addedMs: 1 }];
  wire.history = [runFixture];
  render(
    <RpcProvider client={wire.client}>
      <LogSources sources={[]} onAdd={vi.fn()} onRemove={vi.fn()} />
    </RpcProvider>,
  );
  await advance();
  toggle();
  await advance();
  expect(offered()).toEqual([runFixture.id]);
  expect(screen.getByRole("option", { name: /^gamma · web · / })).toBeVisible();
});

test.each([
  ["runtime.overview", "실행 중인 것을 읽지 못했습니다.", "최근 실행을 읽지 못했습니다."],
  ["runtime.runs", "최근 실행을 읽지 못했습니다.", "실행 중인 것을 읽지 못했습니다."],
])("%s 만 실패해도 나머지는 고를 수 있다", async (method, shown, hidden) => {
  const wire = new RunWire();
  wire.runs = [live];
  wire.history = recent;
  wire.holdOverview = true;
  if (method === "runtime.runs") wire.historyFails = true;
  render(
    <RpcProvider client={wire.client}>
      <LogSources sources={[]} onAdd={vi.fn()} onRemove={vi.fn()} />
    </RpcProvider>,
  );
  await advance();
  toggle();
  await advance();
  expect(screen.queryByText("실행 중인 것을 읽지 못했습니다.")).toBeNull();
  if (method === "runtime.overview") act(() => wire.reject(method, "internal"));
  else
    act(() =>
      wire.reply(
        "runtime.overview",
        wire.overview({ scope: { kind: "all" }, text: null, kinds: [], states: ["live"], cursor: null }),
      ),
    );
  await advance();
  expect(screen.getByText(shown)).toBeVisible();
  expect(screen.queryByText(hidden)).toBeNull();
  expect(offered()[0]).toBe(method === "runtime.overview" ? "done-0" : "old-live");
  expect(screen.getByLabelText("소스 경로 또는 ID")).toBeEnabled();
});

test("숨긴 창에서는 고르기가 열려 있어도 읽지 않고 다시 보이면 한 번 읽는다", async () => {
  let hidden = false;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => (hidden ? "hidden" : "visible"));
  const show = async (value: boolean) => {
    await act(async () => {
      hidden = !value;
      document.dispatchEvent(new Event("visibilitychange"));
    });
    await advance();
  };
  const { wire } = await setup("p");
  await advance(5000);
  const reads = () => ["runtime.runs", "runtime.overview"].map((method) => wire.requests(method).length);
  const before = reads();
  await show(false);
  act(() => wire.changed("2"));
  await advance(5000);
  expect(reads()).toEqual(before);
  await show(true);
  await advance(5000);
  expect(reads()).toEqual(before.map((count) => count + 1));
  vi.restoreAllMocks();
});
