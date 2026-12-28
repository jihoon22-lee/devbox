import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { recordSearch } from "../search/timings";
import { history, method, mount, region, sample } from "./performance-fixture";

const native = vi.hoisted(() => ({ invoke: vi.fn(), label: "main" }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: native.label }) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

afterEach(() => {
  native.invoke.mockReset();
  native.label = "main";
  Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
  vi.restoreAllMocks();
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
      if (i) {
        // A fixed delay equal to the usual sampling interval cannot establish that the CPU read has finished.
        await act(async () => {
          await vi.advanceTimersByTimeAsync(1000);
        });
        expect(wire.requests(history)).toHaveLength(i - 1);
      }
      await act(async () => {
        await vi.advanceTimersByTimeAsync(5100);
      });
      expect(wire.requests(history)).toHaveLength(i);
      if (i) {
        const id = wire.request(method, i).id;
        await act(async () => wire.deliver({ type: "response", id, result: sample }));
        expect(region("데몬 자원").getByRole("alert")).toHaveTextContent("시간이 초과");
        expect(wire.requests(history)).toHaveLength(i);
        await act(async () => {
          await vi.advanceTimersByTimeAsync(5100);
        });
      }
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
