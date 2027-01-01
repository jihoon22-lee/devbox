import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { PortInfo, ProcessInfo } from "../../rpc/gen/rpc";
import { PortsTable, ProcessesTable, portBrowserUrl } from "./ObservationTables";

const port = (number: number, projectId: string | null, containerId: string | null = null): PortInfo => ({
  port: number,
  proto: "tcp",
  addr: "127.0.0.1",
  pid: null,
  process: null,
  startTimeMs: null,
  runId: null,
  containerId,
  projectId,
});
const actions = { busy: false, request: () => {} };
const process = (pid: number, startTimeMs: number, cpuPercent = 0): ProcessInfo => ({
  pid,
  startTimeMs,
  cpuPercent,
  name: `worker-${pid}-${startTimeMs}`,
  rssBytes: 1048576,
  uid: 1000,
  cwd: null,
  unit: null,
  runId: null,
  projectId: null,
});

test("keyboard focus holds process order with live metrics and never inherits a reused PID", async () => {
  const user = userEvent.setup();
  const request = vi.fn();
  const page = (processes: ProcessInfo[]) => <ProcessesTable processes={processes} actions={{ ...actions, request }} />;
  const a = process(42, 1);
  const b = process(43, 2);
  const c = process(44, 3);
  const view = render(page([a, b]));
  await user.tab();
  const target = screen.getByRole("button", { name: "PID 42 종료" });
  expect(target).toHaveFocus();
  view.rerender(page([c, b, { ...a, cpuPercent: 33.5, rssBytes: 2097152 }]));
  expect(screen.getAllByRole("row")[1]).toContainElement(target);
  expect(target).toHaveFocus();
  expect(screen.getByText("33.5%")).toBeVisible();
  expect(screen.getByText("2.0 MiB")).toBeVisible();
  expect(screen.getByText("새 항목 1개")).toBeVisible();

  const reused = process(42, 4);
  view.rerender(page([reused, c, b]));
  expect(target).not.toBeInTheDocument();
  expect(screen.getByRole("table")).toHaveFocus();
  expect(screen.queryByRole("button", { name: "PID 42 종료" })).toBeNull();
  expect(screen.getByText("새 항목 2개")).toBeVisible();
  await user.keyboard("{Enter}");
  expect(request).not.toHaveBeenCalled();
  await user.click(screen.getByRole("button", { name: "정렬 재개" }));
  expect(screen.getAllByRole("row")[1]).toHaveTextContent(reused.name);
  expect(screen.queryByText("새 항목 2개")).toBeNull();
  await user.click(screen.getByRole("button", { name: "PID 42 종료" }));
  expect(request).toHaveBeenCalledWith(reused);
});
test("a process owner menu holds the order and a removed identity must rejoin as a new arrival", async () => {
  const a = { ...process(51, 1), runId: "first" };
  const b = process(52, 2);
  const page = (processes: ProcessInfo[]) => <ProcessesTable processes={processes} actions={actions} />;
  const view = render(page([a, b]));
  fireEvent.contextMenu(screen.getByText("first"));
  await screen.findByRole("menu");
  view.rerender(page([b, a]));
  await userEvent.keyboard("{Escape}");
  expect(screen.getAllByRole("row")[1]).toHaveTextContent(a.name);
  view.rerender(page([b]));
  expect(screen.queryByText(a.name)).toBeNull();
  view.rerender(page([a, b]));
  expect(screen.queryByText(a.name)).toBeNull();
  expect(screen.getByText("새 항목 1개")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "정렬 재개" }));
  expect(screen.getAllByRole("row")[1]).toHaveTextContent(a.name);
});

const shownPorts = () =>
  screen
    .getAllByRole("row")
    .slice(1)
    .map((row) => within(row).getAllByRole("cell")[0]?.textContent);

test("the current project's ports come first, marked, and every group keeps its order", () => {
  const ports = [port(3000, null), port(5432, "p", "abc"), port(6379, "q", "def"), port(8080, "p"), port(9000, null)];
  const { rerender } = render(<PortsTable ports={ports} actions={actions} projectId="p" />);
  expect(shownPorts()).toEqual(["5432 현재 프로젝트", "8080 현재 프로젝트", "3000", "6379", "9000"]);
  const [, first, second, third] = screen.getAllByRole("row");
  expect(within(first!).getByText("현재 프로젝트")).toBeVisible();
  expect(within(second!).getByText("현재 프로젝트")).toBeVisible();
  expect(within(third!).queryByText("현재 프로젝트")).not.toBeInTheDocument();
  expect(ports.map((row) => row.port)).toEqual([3000, 5432, 6379, 8080, 9000]);

  // Without a current project nothing is reordered or marked.
  rerender(<PortsTable ports={ports} actions={actions} />);
  expect(shownPorts()).toEqual(["3000", "5432", "6379", "8080", "9000"]);
  expect(screen.queryByText("현재 프로젝트")).not.toBeInTheDocument();
});

test.each([
  ["0.0.0.0", "http://127.0.0.1:8080"],
  ["127.0.0.1", "http://127.0.0.1:8080"],
  ["::", "http://[::1]:8080"],
  ["::1", "http://[::1]:8080"],
  ["192.168.1.2", "http://192.168.1.2:8080"],
  ["2001:db8::1", "http://[2001:db8::1]:8080"],
  ["::ffff:127.0.0.1", "http://[::ffff:7f00:1]:8080"],
])("browser uses a valid address for %s", (addr, expected) => {
  expect(portBrowserUrl({ proto: "tcp", addr, port: 8080 })).toBe(expected);
});
test("browser rejects non-TCP, invalid ports and non-IP addresses", () => {
  for (const addr of ["example.com", "abc", "127.0.0.1/path", "127.0.0.1@evil", "999.1.1.1", ":::1"])
    expect(portBrowserUrl({ proto: "tcp", addr, port: 8080 })).toBeUndefined();
  for (const port of [0, -1, 65536, 1.5])
    expect(portBrowserUrl({ proto: "tcp", addr: "127.0.0.1", port })).toBeUndefined();
  expect(portBrowserUrl({ proto: "udp", addr: "127.0.0.1", port: 8080 })).toBeUndefined();
});

test("port focus follows socket identity and never transfers to a new owner", async () => {
  const a = { ...port(3000, null), runId: "first", pid: 222, startTimeMs: 5 };
  const page = (ports: PortInfo[]) => <PortsTable ports={ports} actions={actions} />;
  const view = render(page([a]));
  const owner = screen.getByText("first");
  owner.focus();
  view.rerender(page([port(2000, null), a]));
  expect(owner).toHaveFocus();
  const user = userEvent.setup();
  await user.pointer({ target: owner, keys: "[MouseLeft>]" });
  view.rerender(page([{ ...a, runId: "second" }]));
  await user.pointer({ target: screen.getByText("second"), keys: "[/MouseLeft]" });
  expect(owner).not.toBeInTheDocument();
  expect(screen.getByRole("table")).toHaveFocus();
});
