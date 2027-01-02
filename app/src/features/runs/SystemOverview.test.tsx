import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { activePane } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { SystemOverview } from "./SystemOverview";
import { openSystem, useSystemView } from "./systemView";

const list = (items: unknown[], containers: object = { state: "read", readMs: 1 }, projectsUnavailable = false) => ({
  items,
  projectsUnavailable,
  containers,
});

const gib = 1024 ** 3;

test("system overview shows actual resource values without requesting ports", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="system" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.system")).toHaveLength(1));
  await act(async () =>
    wire.reply("observe.system", {
      memoryTotalBytes: 20 * gib,
      memoryAvailableBytes: 13.9 * gib,
      swapTotalBytes: 4 * gib,
      swapUsedBytes: 0.1 * gib,
      cpuPressure: { some: { avg10: 1.25 } },
      memoryPressure: null,
      ioPressure: null,
      homeFilesystem: { totalBytes: 100 * gib, usedBytes: 25 * gib, availableBytes: 75 * gib },
    }),
  );
  expect(await screen.findByText("6.1/20GB")).toBeInTheDocument();
  expect(screen.getByText("1.25%")).toBeInTheDocument();
  expect(wire.requests("observe.port_list")).toHaveLength(0);
});

test("ports overview lists owners and retries failures without querying system metrics", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="ports" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  await act(async () => wire.fail("observe.port_list"));
  expect(await screen.findByRole("alert")).toHaveTextContent("포트를 불러오지 못했습니다");
  fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(2));
  await act(async () =>
    wire.reply(
      "observe.port_list",
      list([
        {
          port: 8080,
          proto: "tcp",
          addr: "127.0.0.1",
          pid: 123,
          process: "owned",
          startTimeMs: 1,
          projectId: "p",
          runId: "run-1",
          containerId: null,
        },
      ]),
    ),
  );
  expect(await screen.findByText("8080")).toBeInTheDocument();
  expect(screen.getByText("owned")).toBeInTheDocument();
  expect(screen.getByText("123")).toBeInTheDocument();
  expect(wire.requests("observe.system")).toHaveLength(0);
});

test("ports overview of a project says its ports come first and marks them", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="ports" projectId="p" />
    </RpcProvider>,
  );
  expect(screen.getByText("현재 프로젝트 관련 포트를 먼저 표시합니다.")).toBeVisible();
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  const row = (port: number, projectId: string | null) => ({
    port,
    proto: "tcp",
    addr: "127.0.0.1",
    pid: null,
    process: null,
    startTimeMs: null,
    runId: null,
    containerId: projectId ? "abc" : null,
    projectId,
  });
  await act(async () => wire.reply("observe.port_list", list([row(3000, null), row(8080, "p")])));
  const rows = await screen.findAllByRole("row");
  expect(rows[1]).toHaveTextContent("8080");
  expect(rows[1]).toHaveTextContent("현재 프로젝트");
  expect(rows[2]).toHaveTextContent("3000");
  expect(rows[2]).not.toHaveTextContent("현재 프로젝트");
});

test.each([
  ["read", undefined],
  ["notInstalled", undefined],
  ["notAnswering", "Docker가 답하지 않아 컨테이너 포트가 빠져 있습니다."],
  ["tooSlow", "Docker가 3초 안에 답하지 않아 컨테이너 포트가 빠져 있습니다."],
  ["unreadable", "컨테이너를 읽지 못해 컨테이너 포트가 빠져 있습니다."],
] as const)("ports whose containers were %s say so above the host rows", async (state, text) => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="ports" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  expect(wire.request("observe.port_list").params).toEqual({ containers: "now" });
  const host = { port: 8123, proto: "tcp", addr: "127.0.0.1", pid: null, process: "owned", startTimeMs: null };
  // Unreadable port text is the one answer without a time; the others carry the last good read's.
  const readMs = state === "unreadable" ? undefined : new Date(2026, 0, 1, 9, 5).getTime();
  await act(async () => wire.reply("observe.port_list", list([host], { state, readMs }, state === "read")));
  expect(await screen.findByText("8123")).toBeVisible();
  expect(screen.queryByText(/컨테이너 포트가 빠져/)?.textContent).toBe(text);
  expect(screen.queryByText("컨테이너를 마지막으로 읽은 시각은 09:05입니다.") !== null).toBe(!!text && !!readMs);
  expect(screen.queryByText("프로젝트 목록을 읽지 못해 소속을 표시할 수 없습니다.") !== null).toBe(state === "read");
});

test("a re-read that fails keeps the rows it had, under the reason", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="ports" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  const host = { port: 8123, proto: "tcp", addr: "127.0.0.1", pid: null, process: "owned", startTimeMs: null };
  await act(async () => wire.reply("observe.port_list", list([host])));
  expect(await screen.findByText("8123")).toBeVisible();
  const table = screen.getByRole("table");
  await act(async () => vi.advanceTimersByTimeAsync(3100));
  await act(async () => wire.fail("observe.port_list"));
  expect(await screen.findByRole("alert")).toHaveTextContent("포트를 불러오지 못했습니다");
  // The same table, not one drawn anew: an open menu stays.
  expect(screen.getByRole("table")).toBe(table);
  expect(screen.getByText("8123")).toBeVisible();
  expect(screen.getByRole("button", { name: "다시 시도" })).toBeVisible();
  vi.useRealTimers();
});

test("user units overview polls only its own read-only query and retries a failure", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="units" projectId="p" />
    </RpcProvider>,
  );
  expect(screen.getByRole("heading", { name: "사용자 서비스" })).toBeVisible();
  await waitFor(() => expect(wire.requests("observe.units")).toHaveLength(1));
  expect(wire.request("observe.units").params).toEqual({});
  await act(async () => wire.fail("observe.units"));
  expect(await screen.findByRole("alert")).toHaveTextContent("사용자 서비스를 불러오지 못했습니다");
  fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("observe.units")).toHaveLength(2));
  await act(async () =>
    wire.reply("observe.units", {
      available: true,
      truncated: false,
      items: [
        {
          name: "app-backup.timer",
          description: "Nightly app backup",
          loadState: "loaded",
          activeState: "active",
          subState: "waiting",
          kind: "timer",
        },
        {
          name: "app-web.service",
          description: "App web server",
          loadState: "loaded",
          activeState: "active",
          subState: "running",
          kind: "service",
          projectId: "p",
        },
      ],
    }),
  );
  const rows = await screen.findAllByRole("row");
  expect(rows[1]).toHaveTextContent("app-web.service 현재 프로젝트");
  expect(rows[2]).toHaveTextContent("app-backup.timer");
  for (const method of ["observe.system", "observe.port_list", "observe.processes"])
    expect(wire.requests(method)).toHaveLength(0);
  // The only control inspects usage. It never starts or stops a unit.
  const show = screen.getByRole("button", { name: "app-web.service 자원 상세" });
  expect(screen.getAllByRole("button")).toEqual([show]);
  expect(wire.requests("observe.task_resources")).toHaveLength(0);
  fireEvent.click(show);
  await waitFor(() => expect(wire.requests("observe.task_resources")).toHaveLength(1));
  expect(wire.request("observe.task_resources").params).toEqual({ kind: "unit", id: "app-web.service" });
});

test("a user manager that does not answer in time is named as the cause, with the next step", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="units" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.units")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("observe.units").id,
      error: { code: "observe.source_unavailable" },
    }),
  );
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(
    "systemd 사용자 관리자가 제때 답하지 않았거나 답을 읽지 못해 사용자 서비스를 불러오지 못했습니다",
  );
  expect(alert).toHaveTextContent("다시 시도하고, 계속되면 터미널에서 systemctl --user status를 확인하세요.");
  fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
  await waitFor(() => expect(wire.requests("observe.units")).toHaveLength(2));
  // Another failure keeps the plain title and no systemd hint.
  await act(async () => wire.fail("observe.units"));
  await waitFor(() => expect(screen.getByRole("alert")).not.toHaveTextContent("systemctl"));
  expect(screen.getByRole("alert")).toHaveTextContent("사용자 서비스를 불러오지 못했습니다");
});

test("ports overview links port rows with runId to their run panes without reading the run first", async () => {
  resetWorkbench();
  useCurrentProject.setState({ id: undefined, unlinked: false });
  useSystemView.setState({ view: "ports" });
  const wire = new ProjectWire();
  renderSection(<></>, { client: wire.client });
  act(() => openSystem());
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  const port = (number: number, runId: string | null, projectId: string | null) => ({
    port: number,
    proto: "tcp",
    addr: "127.0.0.1",
    pid: number,
    process: "node",
    startTimeMs: 1,
    projectId,
    runId,
    containerId: null,
  });
  await act(async () =>
    wire.reply(
      "observe.port_list",
      list([port(3000, "run-1", "p1"), port(4000, "run-2", null), port(5000, null, null)]),
    ),
  );
  expect(screen.queryByRole("button", { name: /^포트 5000 · .* 실행 열기$/ })).toBeNull();
  fireEvent.click(await screen.findByRole("button", { name: "포트 4000 · run-2 실행 열기" }));
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "run", id: "run-2" });
  // The pane reads the run itself; the port needed no project.
  await waitFor(() => expect(wire.requests("runtime.get").length).toBeGreaterThan(0));
  expect(wire.request("runtime.get").params).toEqual({ runId: "run-2" });
  resetWorkbench();
});

test("empty partial port data only describes the host", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <SystemOverview view="ports" />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  await act(async () => wire.reply("observe.port_list", list([], { state: "tooSlow" })));
  expect(await screen.findByText("호스트에 열린 포트가 없습니다.")).toBeVisible();
});
