import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectDataProvider } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { recordSearch } from "../search/timings";
import { useSettingsUi } from "./open";
import { RunStoragePanel, useStorageSample } from "./RunStoragePanel";
import { SettingsPage } from "./SettingsPage";

const native = vi.hoisted(() => ({ invoke: vi.fn(), label: "main" }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: native.label }) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const method = "system.performance";
const sample = { cpuPercent: 136.25, rssBytes: 40 * 1024 * 1024, sampleMs: 530 };
const history = "runtime.summary";
const region = (name: string) => within(screen.getByRole("region", { name }));
function mount(wire = new ProjectWire()) {
  useSettingsUi.getState().setTab("performance");
  render(
    <RpcProvider client={wire.client}>
      <ProjectDataProvider>
        <SettingsPage />
      </ProjectDataProvider>
    </RpcProvider>,
  );
  return wire;
}

afterEach(() => {
  cleanup();
  useCurrentProject.getState().set(undefined);
  useSettingsUi.getState().setTab("general");
  native.invoke.mockReset();
  native.label = "main";
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  vi.restoreAllMocks();
});

const measured = (rows: number) => ({
  rev: "1",
  active: 0,
  activeServices: 0,
  storage: { rows, logFiles: 1, logBytes: rows * 10, recordBytes: 1000, partial: false },
});

test("storage history and the original measurement time survive leaving and reopening performance settings", async () => {
  const wire = mount();
  const refresh = () => screen.getByRole("button", { name: "다시 측정" });
  const panel = () => screen.getByRole("region", { name: "실행 이력과 로그" });
  const cpu = async (request: number) => {
    await waitFor(() => expect(wire.requests(method)).toHaveLength(request));
    await act(async () => wire.reply(method, sample));
    await waitFor(() => expect(refresh()).toBeEnabled());
  };
  await cpu(1);
  const first = Date.UTC(2026, 11, 27, 12, 30);
  const now = vi.spyOn(Date, "now").mockReturnValue(first);
  fireEvent.click(refresh());
  await act(async () => wire.reply(history, measured(26)));
  await cpu(2);
  act(() => useSettingsUi.getState().setTab("general"));
  expect(screen.queryByRole("region", { name: "실행 이력과 로그" })).toBeNull();
  now.mockReturnValue(first + 60_000);
  act(() => useSettingsUi.getState().setTab("performance"));
  await cpu(3);
  expect(wire.requests(history)).toHaveLength(1);
  expect(panel()).toHaveTextContent("26건");
  expect(panel().querySelector("time")).toHaveAttribute("datetime", new Date(first).toISOString());
  fireEvent.click(refresh());
  await act(async () => wire.reply(history, measured(28)));
  await cpu(4);
  expect(panel()).toHaveTextContent("+2건");
  expect(panel()).toHaveTextContent("로그 +20 B");
  expect(panel().querySelector("time")).toHaveAttribute("datetime", new Date(first + 60_000).toISOString());
});

function Meter({ name, visible = true }: { name: string; visible?: boolean }) {
  const { sample, measure } = useStorageSample(visible);
  return (
    <section aria-label={name}>
      <button type="button" onClick={measure}>
        {name}
      </button>
      <RunStoragePanel sample={sample} />
    </section>
  );
}

test("hiding during a refresh preserves the displayed change or partial warning", async () => {
  const wire = new ProjectWire();
  const meter = (visible: boolean) => (
    <RpcProvider client={wire.client}>
      <Meter name="측정" visible={visible} />
    </RpcProvider>
  );
  const view = render(meter(true));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const read = () => fireEvent.click(screen.getByRole("button", { name: "측정" }));
  const finish = async (rows: number, partial = false) => {
    read();
    const value = measured(rows);
    value.storage.partial = partial;
    await act(async () => wire.reply(history, value));
  };
  const panel = screen.getByRole("region", { name: "실행 이력과 로그" });
  const interrupt = async () => {
    const shown = panel.textContent;
    read();
    const id = wire.request(history, -1).id;
    view.rerender(meter(false));
    expect(wire.sent).toContainEqual({ type: "cancel", id });
    view.rerender(meter(true));
    await act(async () => wire.deliver({ type: "response", id, result: measured(80) }));
    expect.soft(panel.textContent).toBe(shown);
  };
  await finish(26);
  await finish(28);
  expect(panel).toHaveTextContent("로그 +20 B");
  await interrupt();
  await finish(29, true);
  expect(panel).toHaveTextContent("일부 로그");
  await interrupt();
  await finish(31);
  expect(panel).toHaveTextContent("로그 +30 B");
  expect(wire.requests(history)).toHaveLength(6);
});

test("storage history ignores a late earlier request and never follows a client to a different daemon", async () => {
  class Wire extends ProjectWire {
    daemon = "first";
    override deliver(message: unknown) {
      if (message && typeof message === "object" && "type" in message && message.type === "welcome")
        return super.deliver({ ...message, daemonId: this.daemon });
      super.deliver(message);
    }
  }
  const wire = new Wire();
  const meters = (names: string[]) => (
    <RpcProvider client={wire.client}>
      {names.map((name) => (
        <Meter key={name} name={name} />
      ))}
    </RpcProvider>
  );
  const view = render(meters(["A", "B"]));
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  const ask = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
  const finish = (index: number, rows: number) =>
    act(async () => wire.deliver({ type: "response", id: wire.requests(history)[index]!.id, result: measured(rows) }));
  // Equal wall-clock times cannot order concurrent requests.
  vi.spyOn(Date, "now").mockReturnValue(Date.UTC(2026, 11, 27, 12, 30));
  ask("A");
  ask("B");
  await finish(1, 80);
  await finish(0, 12);
  expect(screen.getByRole("region", { name: "A" })).toHaveTextContent("80건");
  view.rerender(meters(["C"]));
  expect(wire.requests(history)).toHaveLength(2);
  ask("C");
  await finish(2, 85);
  expect(screen.getByRole("region", { name: "C" })).toHaveTextContent("+5건");
  view.rerender(meters([]));
  act(() => wire.close());
  wire.daemon = "second";
  act(() => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  view.rerender(meters(["D"]));
  expect(screen.getByRole("region", { name: "D" })).not.toHaveTextContent("85건");
  ask("D");
  await finish(3, 100);
  expect(screen.getByRole("region", { name: "D" })).toHaveTextContent("100건");
  expect(screen.queryByText(/직전 전체 측정/)).toBeNull();
  ask("D");
  act(() => wire.close());
  wire.daemon = "third";
  act(() => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await finish(4, 101);
  ask("D");
  await act(async () => wire.fail(history));
  expect(screen.getByRole("alert")).toBeVisible();
  expect(screen.getByRole("region", { name: "D" }).querySelector("time")).toBeNull();
  ask("D");
  await finish(6, 120);
  expect(screen.getByRole("region", { name: "D" })).toHaveTextContent("120건");
  expect(screen.queryByText(/직전 전체 측정/)).toBeNull();
});

test("refresh keeps the last storage reading and change through a timeout, failure and retry", async () => {
  vi.useFakeTimers();
  try {
    const wire = mount();
    const panel = () => screen.getByRole("region", { name: "실행 이력과 로그" });
    const refresh = () => screen.getByRole("button", { name: "다시 측정" });
    const advance = async (ms = 50) =>
      act(async () => {
        await vi.advanceTimersByTimeAsync(ms);
      });
    const request = async () => {
      expect(refresh()).toBeEnabled();
      fireEvent.click(refresh());
      await advance();
      wire.reply(method, sample);
      await advance();
    };
    await advance();
    wire.reply(method, sample);
    await advance();
    for (const rows of [26, 28]) {
      await request();
      await act(async () => wire.reply(history, measured(rows)));
    }
    const at = panel().querySelector("time")?.dateTime;
    expect(at).toBeTruthy();
    const previous = () => {
      expect.soft(panel()).toHaveTextContent("28건");
      expect.soft(panel()).toHaveTextContent("로그 +20 B");
      expect.soft(panel().querySelector("time")?.dateTime).toBe(at);
    };
    await request();
    expect(within(panel()).getByRole("status")).toBeVisible();
    previous();
    const late = wire.request(history, -1);
    await advance(5100);
    expect(within(panel()).getByRole("alert")).toBeVisible();
    previous();
    await request();
    expect(within(panel()).queryByRole("alert")).toBeNull();
    await act(async () => wire.fail(history));
    expect(within(panel()).getByRole("alert")).toBeVisible();
    previous();
    await request();
    await act(async () => wire.deliver({ type: "response", id: late.id, result: measured(50) }));
    previous();
    await act(async () => wire.reply(history, measured(31)));
    expect(panel()).toHaveTextContent("31건");
    expect(panel()).toHaveTextContent("로그 +30 B");
    expect(within(panel()).queryByRole("alert")).toBeNull();
    expect(refresh()).toBeEnabled();
  } finally {
    vi.useRealTimers();
  }
});

test("run storage is read on demand and growth only compares complete measurements", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  await act(async () => wire.reply(method, sample));
  await screen.findByText("40.00 MiB");
  expect(wire.requests(history)).toHaveLength(0);
  const measure = async (request: number, rows: number, logBytes: number, partial = false) => {
    fireEvent.click(screen.getByRole("button", { name: "다시 측정" }));
    await waitFor(() => expect(wire.requests(history)).toHaveLength(request));
    expect(wire.requests(history).at(-1)?.params).toEqual({ storage: true });
    await act(async () => {
      wire.reply(history, {
        rev: "1",
        active: 1,
        activeServices: 0,
        storage: { rows, logFiles: 3, logBytes, recordBytes: 1024, partial },
      });
      wire.reply(method, sample);
    });
    await waitFor(() => expect(screen.getByRole("button", { name: "다시 측정" })).toBeEnabled());
    return screen.getByRole("region", { name: "실행 이력과 로그" });
  };
  const mib = 1024 * 1024;
  expect(await measure(1, 23, 2 * mib)).toHaveTextContent("23건");
  expect(await measure(2, 24, 3 * mib)).toHaveTextContent("+1건");
  expect(await measure(3, 25, 5 * mib, true)).toHaveTextContent("일부");
  const latest = await measure(4, 26, 6 * mib);
  expect(latest).toHaveTextContent("+2건");
  expect(latest).toHaveTextContent("+3.00 MiB");
  act(() => wire.close());
  expect(latest).not.toHaveTextContent("26건");
});

test("log growth under one KiB survives hiding the same window without duplicating a walk", async () => {
  let visibility: DocumentVisibilityState = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
  vi.useFakeTimers();
  try {
    const wire = mount();
    const refresh = () => screen.getByRole("button", { name: "다시 측정" });
    const settle = async () =>
      act(async () => {
        await vi.advanceTimersByTimeAsync(45);
      });
    await settle();
    wire.reply(method, sample);
    await settle();
    for (const logBytes of [900, 937]) {
      fireEvent.click(refresh());
      await settle();
      wire.reply(method, sample);
      await settle();
      expect.soft(refresh()).toBeDisabled();
      wire.reply(history, {
        rev: "1",
        active: 0,
        activeServices: 0,
        storage: { rows: 1, logFiles: 1, logBytes, recordBytes: 4000, partial: false },
      });
      await settle();
      if (logBytes === 900) {
        visibility = "hidden";
        fireEvent(document, new Event("visibilitychange"));
        visibility = "visible";
        fireEvent(document, new Event("visibilitychange"));
        await settle();
        if (wire.requests(method).length === 3) wire.reply(method, sample);
        await settle();
        expect(wire.requests(history)).toHaveLength(1);
      }
    }
    expect(region("실행 이력과 로그").getByText(/직전 전체 측정/)).toHaveTextContent("로그 +37 B");
  } finally {
    vi.useRealTimers();
  }
});

test("same names and summary labels remain distinct without displaying project paths", async () => {
  const wire = new ProjectWire();
  const items = [
    { ...projects[0], id: "12345678a", name: "api", path: "/private/north/api" },
    { ...projects[1], id: "12345678b", name: "api", path: "/private/south/api" },
    { ...projects[1], id: "abcdefgh0234", name: "모든 프로젝트", path: "/private/label" },
  ];
  useCurrentProject.getState().set("12345678a");
  items.forEach(({ id }, i) => recordSearch(wire.client, ["files"], [id], i + 11));
  recordSearch(wire.client, ["files"], null, 50);
  recordSearch(wire.client, ["code"], ["unknown1"], 24);
  mount(wire);
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(1));
  await act(async () => wire.reply("projects.list", { rev: "1", items }));
  const rows = region("검색 시간");
  expect(await rows.findByRole("row", { name: /api.*12345678a.*현재/ })).toHaveTextContent("11 ms");
  expect(rows.getByRole("row", { name: /api.*12345678b/ })).toHaveTextContent("12 ms");
  expect(rows.getByRole("row", { name: /모든 프로젝트.*abcdefgh/ })).toHaveTextContent("13 ms");
  expect(rows.getByRole("rowheader", { name: "모든 프로젝트" })).toBeVisible();
  expect(rows.getByRole("row", { name: /unknown1/ })).toHaveTextContent("24 ms");
  expect(document.body.textContent).not.toContain("/private");
});

test("local counters and private search statistics render while sampling and refresh on demand", async () => {
  const wire = new ProjectWire();
  recordSearch(wire.client, ["notes"], null, 7);
  recordSearch(wire.client, ["files"], ["a"], 12);
  recordSearch(wire.client, ["code"], ["a"], 24);
  mount(wire);
  expect(screen.getByRole("tab", { name: "성능" })).toHaveAttribute("aria-selected", "true");
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  expect(region("RPC 응답").getByText("성공 0건")).toBeVisible();
  expect(region("연결과 구독").getByText(/활성 1개/)).toBeVisible();
  expect(region("앱 시작").getByText("이 창 연결 준비")).toBeVisible();
  await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
  const searches = region("검색 시간");
  const row = await searches.findByRole("row", { name: /devbox/ });
  expect(row).toHaveTextContent("24 ms");
  expect(row).toHaveTextContent("12 ms");
  expect(searches.getByText("노트 전체")).toBeVisible();
  expect(document.body.textContent).not.toContain("/fixture");
  await act(async () => wire.reply(method, sample));
  expect(await region("데몬 자원").findByText("136.25%")).toBeVisible();
  expect(region("데몬 자원").getByText("40.00 MiB")).toBeVisible();
  expect(region("데몬 자원").getByText(/530 ms/)).toBeVisible();
  expect(region("RPC 응답").getByText("성공 1건")).toBeVisible();
  expect(native.invoke).not.toHaveBeenCalled();
  expect(wire.requests(method)).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "다시 측정" }));
  await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
  await act(async () => wire.reply(method, { ...sample, cpuPercent: 0 }));
  expect(await screen.findByText("0.00%")).toBeVisible();
  expect(screen.queryByText("136.25%")).not.toBeInTheDocument();
});

test("failure and a lost connection never hide local numbers or pass a previous resource sample off as current", async () => {
  const wire = mount();
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  await act(async () => wire.fail(method));
  expect(await region("데몬 자원").findByRole("alert")).toHaveTextContent("데몬 자원을 측정하지 못했습니다");
  expect(region("검색 시간").getByText(/완료된 검색이 없습니다/)).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "다시 측정" }));
  await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
  await act(async () => wire.reply(method, sample));
  await screen.findByText("40.00 MiB");
  act(() => wire.close());
  expect(await screen.findByText("연결되면 데몬 자원을 측정합니다.")).toBeVisible();
  expect(screen.queryByText("40.00 MiB")).not.toBeInTheDocument();
  expect(region("연결과 구독").getByText("끊김 1회")).toBeVisible();
  act(() => wire.connect());
  await waitFor(() => expect(wire.requests(method)).toHaveLength(3));
  expect(region("연결과 구독").getByText("복구 1회")).toBeVisible();
});

test.each(["visible", "panel", "cpu", "bridge", "subscription", "tab"])(
  "the isolated Windows probe reads only visible numeric timings (%s)",
  async (scenario) => {
    const { performanceView } = await import("../../../acceptance/terminal-probe");
    native.invoke.mockImplementation(async (command) => {
      if (command === "plugin:app|identifier") return "io.github.jihoon22lee.devbox.accept";
      if (command === "startup_timings")
        return {
          attempts: 1,
          phases: { bridge: 1705 },
          firstData: { elapsedMs: 2221, visible: true },
        };
      return true;
    });
    Object.assign(window, {
      __TAURI_INTERNALS__: { metadata: { currentWindow: { label: "main" } }, invoke: native.invoke },
    });
    const open = vi.fn();
    render(
      <nav aria-label="섹션">
        <button type="button" aria-label="설정" onClick={open}>
          설정
        </button>
      </nav>,
    );
    const wire = mount();
    await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
    await act(async () => {
      wire.reply("projects.list", { rev: "1", items: projects });
      wire.reply(method, sample);
    });
    await screen.findByText("40.00 MiB");
    if (scenario !== "visible") {
      if (scenario === "panel") screen.getByRole("tabpanel", { name: "성능" }).hidden = true;
      if (scenario === "cpu") screen.getByText("136.25%").style.display = "none";
      if (scenario === "bridge") screen.getByText("1,705 ms").style.opacity = "0";
      if (scenario === "subscription") screen.getByText(/활성 1개/).style.visibility = "hidden";
      if (scenario === "tab") screen.getByRole("tab", { name: "성능" }).hidden = true;
      await expect(performanceView()).rejects.toThrow("Hidden");
      return;
    }
    const reading = await performanceView();
    expect(open).toHaveBeenCalledOnce();
    expect(reading).toEqual({
      cpuPercent: 136.25,
      rssMiB: 40,
      active: 1,
      p50Ms: expect.any(Number),
      p95Ms: expect.any(Number),
      bridgeMs: 1705,
      firstMs: 2221,
    });
  },
);

test("invalid numbers and a failed native read do not expose raw diagnostics or replace the local counters", async () => {
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  native.invoke.mockImplementation(async (name) => {
    if (name === "startup_timings") throw new Error("private-path");
    return true;
  });
  const wire = mount();
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  await act(async () => wire.reply(method, { ...sample, rssBytes: -1 }));
  expect(await region("데몬 자원").findByRole("alert")).toBeVisible();
  expect(await region("앱 시작").findByRole("alert")).toHaveTextContent("앱 시작 기록을 읽지 못했습니다");
  expect(region("RPC 응답").getByText("성공 0건")).toBeVisible();
  expect(document.body.textContent).not.toMatch(/private-path|NaN|136.25%/);
});

test("ten unacknowledged timeouts settle locally and release every diagnostic request", async () => {
  vi.useFakeTimers();
  try {
    const wire = new ProjectWire();
    const calls = vi.spyOn(wire.client, "call");
    const settled: string[] = [];
    mount(wire);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(50);
    });
    for (let i = 0; i < 10; i++) {
      if (i) fireEvent.click(screen.getByRole("button", { name: "다시 측정" }));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(50);
      });
      const last = calls.mock.calls.findLastIndex(([name]) => name === method);
      const result = calls.mock.results[last];
      if (!result || result.type !== "return") throw Error("Expected a pending sample");
      void result.value.catch((error: { code: string }) => settled.push(error.code));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5100);
      });
    }
    expect(wire.requests(method)).toHaveLength(10);
    expect(wire.requests(history)).toHaveLength(9);
    const requests = [...wire.requests(method), ...wire.requests(history)];
    const cancelled = wire.sent.filter((item) => item.type === "cancel");
    expect(cancelled).toHaveLength(requests.length);
    expect(new Set(cancelled.map(({ id }) => id))).toEqual(new Set(requests.map(({ id }) => id)));
    const pending = Reflect.get(wire.client, "pending") as Map<unknown, unknown>;
    expect(requests.filter(({ id }) => pending.has(id))).toHaveLength(0);
    expect(settled).toEqual(Array(10).fill("cancelled"));
    expect(wire.client.diagnostics().rpc).toMatchObject({ failed: 0, cancelled: 0 });
  } finally {
    vi.useRealTimers();
  }
});

test("an unresponsive daemon sample times out without blocking local refresh or accepting late data", async () => {
  vi.useFakeTimers();
  try {
    const wire = mount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(50);
    });
    const first = wire.request(method);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5100);
    });
    expect(region("데몬 자원").getByRole("alert")).toHaveTextContent("시간이 초과");
    expect(wire.sent).toContainEqual({ type: "cancel", id: first.id });
    expect(screen.getByRole("button", { name: "다시 측정" })).toBeEnabled();
    recordSearch(wire.client, ["notes"], null, 15);
    fireEvent.click(screen.getByRole("button", { name: "다시 측정" }));
    expect(region("검색 시간").getByText("노트 전체")).toBeVisible();
    expect(wire.requests(method)).toHaveLength(2);
    await act(async () => {
      wire.reply(method, sample);
      wire.deliver({ type: "response", id: first.id, result: { ...sample, cpuPercent: 999 } });
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(screen.getByText("136.25%")).toBeVisible();
    expect(screen.queryByText("999.00%")).not.toBeInTheDocument();
  } finally {
    vi.useRealTimers();
  }
});

test("a hidden page does not request a CPU sample, and leaving the tab cancels a pending one", async () => {
  let visibility: DocumentVisibilityState = "hidden";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
  const wire = mount();
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests(method)).toHaveLength(0);
  visibility = "visible";
  fireEvent(document, new Event("visibilitychange"));
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  fireEvent.click(screen.getByRole("tab", { name: "일반" }));
  await waitFor(() => expect(wire.sent).toContainEqual({ type: "cancel", id: wire.request(method).id }));
});

test.each(["main", "popout-agent-owned"])("native startup is restricted to the main window (%s)", async (label) => {
  native.label = label;
  Object.assign(window, { __TAURI_INTERNALS__: {} });
  native.invoke.mockImplementation(async (name) =>
    name === "startup_timings"
      ? {
          attempts: 2,
          phases: {
            supervise: 440,
            systemd: 700,
            "user-manager": 700,
            "bundle-read": 805,
            "bundle-hash": 806,
            "install-kept": 1120,
            setup: 1720,
            doctor: 1720,
            bridge: 2100,
          },
          firstData: { elapsedMs: 2310, visible: false },
        }
      : true,
  );
  const wire = mount();
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  const startup = region("앱 시작");
  if (label === "main") {
    expect(await startup.findByText("2,100 ms")).toBeVisible();
    expect(startup.getByText("내장 데몬 정보 준비")).toBeVisible();
    expect(startup.getByText("설치용 해시 준비")).toBeVisible();
    expect(startup.queryByText(/무결성 확인/)).not.toBeInTheDocument();
    expect(startup.getByText(/같은 명령/)).toBeVisible();
    expect(startup.getByText("설치본 유지")).toBeVisible();
    expect(startup.getByText(/숨김.*최소화.*상태 미확인/)).toBeVisible();
    expect(startup.queryByText("에이전트 목록 첫 표시")).toBeNull();
    expect(startup.getByText("2,310 ms")).toBeVisible();
    expect(startup.getByText(/시도 2회/)).toBeVisible();
  } else {
    expect(native.invoke).not.toHaveBeenCalledWith("startup_timings");
    expect(startup.getByText(/Windows 앱의 주 창/)).toBeVisible();
  }
});
