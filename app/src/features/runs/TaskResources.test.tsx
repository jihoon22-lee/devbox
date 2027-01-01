import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { ProjectWire } from "../projects/test-wire";
import { ResourceButton, ResourcePanel } from "./TaskResources";

const method = "observe.task_resources";
const target = { kind: "agent" as const, id: "a" };
const host = {
  memoryTotalBytes: 16 * 2 ** 30,
  memoryAvailableBytes: 4 * 2 ** 30,
  swapTotalBytes: 8 * 2 ** 30,
  swapUsedBytes: 2 * 2 ** 30,
  cpuPressure: { some: { avg10: 30 } },
  memoryPressure: { full: { avg10: 1 } },
  ioPressure: { full: { avg10: 4 } },
  homeFilesystem: null,
};
const sample = {
  cpuPercent: 145,
  memoryBytes: 280 * 1024 * 1024,
  processCount: 2,
  portCount: 1,
  status: "observed" as const,
};
function snapshot(now = Date.now()) {
  return {
    attribution: "scope",
    limited: false,
    ports: [3200],
    portsComplete: true,
    processes: [
      { pid: 123, name: "cargo", startTimeMs: 4, parentPid: null, cpuPercent: 1, memoryBytes: 4 * 1024 * 1024 },
      { pid: 402, parentPid: 123, name: "rustc", startTimeMs: 33, cpuPercent: 144, memoryBytes: 276 * 1024 * 1024 },
    ],
    samples: [
      { ...sample, atMs: now - 3000, cpuPercent: null, memoryBytes: 120 * 1024 * 1024 },
      { ...sample, atMs: now },
    ],
  };
}
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
async function setup() {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ResourceButton target={target} label="빌드" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests(method)).toHaveLength(0);
  expect(wire.requests("observe.system")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "빌드 자원 상세" }));
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  return wire;
}
test("expanded task shows attributable children, history, pressures and owned ports without loading the entire host", async () => {
  const wire = await setup();
  expect(wire.request(method).params).toEqual(target);
  await act(async () => {
    wire.reply(method, snapshot());
    wire.reply("observe.system", host);
  });
  expect(await screen.findByText("rustc")).toBeVisible();
  expect(screen.getByText(/높은 사용량/)).toBeVisible();
  expect(screen.getByText("3200")).toBeVisible();
  expect(screen.getByText(/상위 PID 123/)).toBeVisible();
  expect(screen.getByRole("img", { name: /메모리 추이/ })).toBeVisible();
  expect(screen.getByText("CPU 30.0%")).toBeVisible();
  expect(screen.getByText("입출력 4.0%")).toBeVisible();
  expect(wire.requests("observe.processes")).toHaveLength(0);
  expect(wire.requests("observe.port_list")).toHaveLength(0);
  expect(wire.requests("observe.kill")).toHaveLength(0);
});
test("an old or incomplete sample cannot claim current high usage or an empty port list", async () => {
  const wire = await setup();
  const old = Date.now() - 60_000;
  await act(async () => wire.reply(method, { ...snapshot(old), limited: true, ports: [], portsComplete: false }));
  expect(await screen.findByText(/오래된 관측/)).toBeVisible();
  expect(screen.queryByText(/높은 사용량/)).toBeNull();
  expect(screen.getByText(/포트 목록 일부 또는 전부/)).toBeVisible();
  expect(screen.getByText(/프로세스 일부만/)).toBeVisible();
});
test("a target without an ownership record never displays zero as its resource use", async () => {
  const wire = await setup();
  await act(async () =>
    wire.reply(method, {
      attribution: "none",
      processes: [],
      ports: [],
      portsComplete: false,
      limited: false,
      samples: [
        {
          atMs: Date.now(),
          cpuPercent: null,
          memoryBytes: null,
          portCount: null,
          processCount: null,
          status: "unavailable",
        },
      ],
    }),
  );
  expect(await screen.findByText(/귀속을 확인할 수 없습니다/)).toBeVisible();
  expect(screen.queryByText("0.0%")).toBeNull();
  expect(screen.queryByText("0 MiB")).toBeNull();
});
test("closing and hiding the resource view stop high frequency reads", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  let visible = true;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => (visible ? "visible" : "hidden"));
  const wire = await setup();
  await act(async () => {
    wire.reply(method, snapshot());
    wire.reply("observe.system", host);
  });
  await act(async () => {
    visible = false;
    fireEvent(document, new Event("visibilitychange"));
  });
  await act(async () => {
    await vi.advanceTimersByTimeAsync(18000);
  });
  expect(wire.requests(method)).toHaveLength(1);
  expect(wire.requests("observe.system")).toHaveLength(1);
  await act(async () => {
    visible = true;
    fireEvent(document, new Event("visibilitychange"));
  });
  await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
  await act(async () => {
    wire.reply(method, snapshot());
    wire.reply("observe.system", host);
  });
  fireEvent.click(screen.getByRole("button", { name: "자원 상세 닫기" }));
  await act(async () => {
    await vi.advanceTimersByTimeAsync(18000);
  });
  expect(wire.requests(method)).toHaveLength(2);
});
test("late agent replies do not attach to a terminal with the same id", async () => {
  const wire = new ProjectWire();
  const panel = (kind: "agent" | "terminal") => (
    <RpcProvider client={wire.client}>
      <ResourcePanel target={{ id: "a", kind }} label="대상" close={vi.fn()} />
    </RpcProvider>
  );
  const view = render(panel("agent"));
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  view.rerender(panel("terminal"));
  await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
  expect(wire.request(method, -1).params).toEqual({ kind: "terminal", id: "a" });
  await act(async () => {
    wire.deliver({ type: "response", id: wire.requests(method)[0]?.id, result: snapshot() });
    wire.reply(method, { ...snapshot(), processes: [], attribution: "session" });
  });
  expect(await screen.findByText(/터미널 세션/)).toBeVisible();
  expect(screen.queryByText("rustc")).toBeNull();
});

test("a retained inactive snapshot is labelled as historical after a failed refresh", async () => {
  const wire = await setup();
  await act(async () => {
    wire.reply(method, {
      ...snapshot(),
      ports: [],
      processes: [],
      samples: [
        { atMs: Date.now(), status: "inactive", cpuPercent: null, memoryBytes: null, portCount: 0, processCount: 0 },
      ],
    });
  });
  expect(await screen.findByText("지금 실행 중인 대상이 없습니다.")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "사용량 다시 읽기" }));
  await waitFor(() => expect(wire.requests(method)).toHaveLength(2));
  await act(async () => wire.fail(method));
  expect(await screen.findByText(/오래된 관측/)).toBeVisible();
  expect(screen.queryByText("지금 실행 중인 대상이 없습니다.")).toBeNull();
  expect(screen.queryByText("없음")).toBeNull();
  expect(screen.getByText("마지막 관측 당시 실행 중인 대상이 없었습니다.")).toBeVisible();
});
test("a pending refresh preserves focus and only starts a single request", async () => {
  const wire = await setup();
  await act(async () => wire.reply(method, snapshot()));
  await screen.findByText("rustc");
  const refresh = screen.getByRole("button", { name: "사용량 다시 읽기" });
  refresh.focus();
  fireEvent.click(refresh);
  await waitFor(() => expect(refresh).toHaveAttribute("aria-disabled", "true"));
  fireEvent.click(refresh);
  expect(refresh).toHaveFocus();
  expect(wire.requests(method)).toHaveLength(2);
  await act(async () => wire.reply(method, snapshot()));
  await waitFor(() => expect(refresh).not.toHaveAttribute("aria-disabled", "true"));
  expect(refresh).toHaveFocus();
});
test("CPU difference uses percentage points and a missing baseline breaks the graph", async () => {
  const wire = await setup();
  const now = Date.now();
  await act(async () =>
    wire.reply(method, {
      ...snapshot(now),
      samples: [
        { ...sample, atMs: now - 9000, cpuPercent: 100 },
        { ...sample, atMs: now - 6000, cpuPercent: null },
        { ...sample, atMs: now - 3000, cpuPercent: 200 },
        { ...sample, atMs: now, cpuPercent: 250 },
      ],
    }),
  );
  expect(await screen.findByText(/직전 대비 \+50.0%p/)).toBeVisible();
  const graph = screen.getByRole("img", { name: /CPU 추이 · 측정 3개/ });
  expect(graph.querySelector("path[stroke=currentColor]")?.getAttribute("d")?.match(/M/g)).toHaveLength(2);
});
