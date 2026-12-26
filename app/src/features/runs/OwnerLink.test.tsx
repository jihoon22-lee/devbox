import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { PortInfo, ProcessInfo } from "../../rpc/gen/rpc";
import { activePane, targetsIn } from "../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { ProjectWire } from "../projects/test-wire";
import { PortsTable, ProcessesTable } from "./ObservationTables";
import { openSystem, useSystemView } from "./systemView";

const actions = { busy: false, request: () => {} };
const port = (patch: Partial<PortInfo>): PortInfo => ({
  port: 3000,
  proto: "tcp",
  addr: "127.0.0.1",
  pid: 812,
  process: "node",
  startTimeMs: 1,
  runId: null,
  containerId: null,
  projectId: null,
  ...patch,
});
const active = () => activePane(useWorkbench.getState().layout);
beforeEach(() => {
  resetWorkbench();
  useCurrentProject.setState({ id: undefined, unlinked: false });
});
afterEach(() => resetWorkbench());

test("a port and a process open the run or container their own row names", () => {
  render(
    <>
      <PortsTable
        ports={[
          port({ runId: "run-a", label: "web" }),
          port({ port: 8080, publishedBy: "box-1", label: "app-web-1" }),
          port({ port: 9000, projectId: "p" }),
        ]}
        actions={actions}
        projectId="p"
      />
      <ProcessesTable
        processes={
          [
            { pid: 812, name: "node", startTimeMs: 1, cpuPercent: 0, rssBytes: 0, runId: "run-a", label: "web" },
            { pid: 813, name: "other", startTimeMs: 1, cpuPercent: 0, rssBytes: 0, runId: null, projectId: null },
            { pid: 814, name: "sh", startTimeMs: 1, cpuPercent: 0, rssBytes: 0, runId: "run-b", projectId: null },
          ] as ProcessInfo[]
        }
        actions={actions}
      />
    </>,
  );
  fireEvent.click(screen.getByRole("button", { name: "포트 3000 · web 실행 열기" }));
  expect(active()).toEqual({ kind: "run", id: "run-a" });
  fireEvent.click(screen.getByRole("button", { name: "포트 8080 · app-web-1 컨테이너 열기" }));
  expect(active()).toEqual({ kind: "container", id: "box-1" });
  // A container published this host port: its process is not ours to end.
  const published = screen.getByRole("button", { name: "포트 8080 · app-web-1 컨테이너 열기" }).closest("tr")!;
  expect(within(published).getByRole("button", { name: "프로세스 종료 불가" })).toBeDisabled();
  const alone = screen.getByRole("row", { name: /9000/ });
  expect(within(alone).getByText("확인되지 않음")).toHaveAttribute(
    "title",
    "어느 실행이나 컨테이너의 포트인지 확인하지 못했습니다.",
  );
  expect(within(alone).getByText("현재 프로젝트")).toBeVisible();
  expect(screen.queryByRole("button", { name: /^포트 9000 · / })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "PID 812 · web 실행 열기" }));
  expect(active()).toEqual({ kind: "run", id: "run-a" });
  // A run without a project is personal; a process of no run has nobody to name.
  expect(within(screen.getByRole("row", { name: /814/ })).getByText("개인")).toBeVisible();
  expect(within(screen.getByRole("row", { name: /813/ })).queryByText("개인")).toBeNull();
  expect(screen.queryByRole("button", { name: /^PID 813 · / })).toBeNull();
});

async function ports() {
  useSystemView.setState({ view: "ports" });
  const wire = new ProjectWire();
  renderSection(<></>, { client: wire.client });
  act(() => openSystem());
  await waitFor(() => expect(wire.requests("observe.port_list")).toHaveLength(1));
  const answer = async (runId: string, nth: number) => {
    await act(async () =>
      wire.reply("observe.port_list", {
        items: [port({ runId, label: "web" })],
        projectsUnavailable: false,
        containers: { state: "read", readMs: nth },
      }),
    );
  };
  const next = async (runId: string) => {
    // Returning to the table may already have triggered the second read.
    await waitFor(() => expect(wire.requests("observe.port_list").length).toBeGreaterThan(1), { timeout: 5000 });
    await answer(runId, 2);
  };
  await answer("run-a", 1);
  return { wire, next };
}
const name = () => screen.findByRole("button", { name: "포트 3000 · web 실행 열기" });

test("the press takes the owner of that moment, and a late run record does not move the pane", async () => {
  const { wire, next } = await ports();
  fireEvent.click(await name());
  expect(active()).toEqual({ kind: "run", id: "run-a" });
  await waitFor(() => expect(wire.requests("runtime.get").length).toBeGreaterThan(0));
  const late = wire.requests("runtime.get");
  expect(new Set(late.map((request) => (request.params as { runId: string }).runId))).toEqual(new Set(["run-a"]));
  act(() => openSystem("ports"));
  const old = await name();
  await next("run-b");
  await waitFor(() => expect(old).not.toBeInTheDocument());
  fireEvent.click(await name());
  expect(active()).toEqual({ kind: "run", id: "run-b" });
  await act(async () => {
    const run = { id: "run-a", projectId: "p", defId: "web", kind: "service", state: "running", startedMs: 1 };
    for (const { id } of late) wire.deliver({ type: "response", id, result: { rev: "1", run } });
  });
  expect(active()).toEqual({ kind: "run", id: "run-b" });
}, 20_000);

test("a menu keeps the run it was opened on, and can put it beside the system pane", async () => {
  const { next } = await ports();
  fireEvent.contextMenu(await name());
  expect(await screen.findByRole("menuitem", { name: "새 탭에서 열기" })).toBeVisible();
  await next("run-b");
  await userEvent.click(screen.getByRole("menuitem", { name: "현재 칸 오른쪽으로" }));
  await waitFor(() => expect(active()).toEqual({ kind: "run", id: "run-a" }));
  const tab = useWorkbench.getState().layout.tabs.find((item) => item.id === useWorkbench.getState().layout.active)!;
  expect(targetsIn(tab.root)).toEqual([
    { kind: "page", name: "system" },
    { kind: "run", id: "run-a" },
  ]);
}, 20_000);

test("the menu key opens the same menu", async () => {
  await ports();
  fireEvent.keyDown(await name(), { key: "ContextMenu" });
  expect(await screen.findByRole("menuitem", { name: "현재 칸 아래로" })).toBeVisible();
});
