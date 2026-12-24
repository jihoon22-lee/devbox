import { focusManager } from "@tanstack/react-query";
import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { create } from "zustand";
import { useLayout } from "../../shell/layout";
import { StatusBar } from "../../shell/StatusBar";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { useCurrentProject } from "../projects/store";
import { RunChips } from "./RunChips";
import { RunsRoute } from "./RunsRoute";
import { SystemOverview } from "./SystemOverview";
import { RunWire, runFixture } from "./test-wire";

beforeEach(() => {
  resetWorkbench();
  useCurrentProject.setState({ id: "p", unlinked: false });
  useLayout.setState({ listCollapsed: false, listAutoCollapsed: false });
  useShown.setState({ view: undefined });
});
afterEach(() => {
  focusManager.setFocused(undefined);
  vi.useRealTimers();
  vi.restoreAllMocks();
  resetWorkbench();
  useCurrentProject.setState({ id: undefined, unlinked: false });
  useLayout.setState({ listCollapsed: false, listAutoCollapsed: false });
});

/** Which view the system pane shows, if it is open. */
const useShown = create<{ view?: "ports" | "processes" }>(() => ({}));
/** Every place of a window that reads the port list. */
function Screen() {
  const view = useShown((state) => state.view);
  return (
    <>
      <StatusBar />
      <RunChips run={runFixture} />
      <RunsRoute />
      {view && <SystemOverview key={view} view={view} />}
    </>
  );
}
const kinds = (wire: RunWire) =>
  wire.requests("observe.port_list").map((request) => (request.params as { containers: string }).containers);
const list = (port: number) => ({
  items: [{ port, proto: "tcp", addr: "127.0.0.1", pid: null, process: null, startTimeMs: null, runId: "run-1" }],
  projectsUnavailable: false,
  containers: { state: "read", readMs: 1 },
});

test("one window reads the port list once every 3 seconds, and freshly only while the list shows", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  let visible = true;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => (visible ? "visible" : "hidden"));
  const wire = new RunWire();
  wire.holdPorts = true;
  renderSection(<Screen />, { client: wire.client });
  const show = (view: "ports" | "processes") => act(() => useShown.setState({ view }));
  const asked = () => kinds(wire);
  const answer = (port: number) =>
    act(async () => {
      wire.reply("observe.port_list", list(port));
      // React Query tells its observers on a timer.
      await vi.advanceTimersByTimeAsync(1);
    });
  const pass = () => act(async () => vi.advanceTimersByTimeAsync(3100));
  const status = () => screen.getByRole("button", { name: /^포트 (\d[\d, ]*|—|없음|조회 실패)$/ });
  await waitFor(() => expect(asked()).toEqual(["recent"]));
  await answer(1000);
  await pass();
  expect(asked()).toEqual(["recent", "recent"]);
  await answer(1001);

  // Opened: one fresh read, and no recent one with it or after it.
  show("ports");
  expect(status()).toHaveTextContent("포트 1001");
  await waitFor(() => expect(asked()).toEqual(["recent", "recent", "now"]));
  expect(status()).toHaveTextContent("포트 1001");
  await answer(2000);
  expect(status()).toHaveTextContent("포트 2000");
  await pass();
  expect(asked()).toEqual(["recent", "recent", "now", "now"]);
  await answer(2001);

  // Closed: the last fresh answer stays until the next recent one.
  show("processes");
  await waitFor(() => expect(asked()).toEqual(["recent", "recent", "now", "now", "recent"]));
  expect(status()).toHaveTextContent("포트 2001");
  await answer(3000);
  expect(status()).toHaveTextContent("포트 3000");
  await pass();
  expect(asked().slice(5)).toEqual(["recent"]);
  await answer(3001);

  await act(async () => {
    visible = false;
    fireEvent(document, new Event("visibilitychange"));
  });
  const before = asked().length;
  await act(async () => vi.advanceTimersByTimeAsync(12_000));
  expect(asked()).toHaveLength(before);
  await act(async () => {
    visible = true;
    fireEvent(document, new Event("visibilitychange"));
  });
  await waitFor(() => expect(asked()).toHaveLength(before + 1));
  await answer(3002);

  // Hidden for less than the interval, it still reads at once when shown.
  for (const next of [false, true])
    await act(async () => {
      visible = next;
      fireEvent(document, new Event("visibilitychange"));
    });
  await waitFor(() => expect(asked()).toHaveLength(before + 2));
});

test("the run list reads the port list itself, and not while it is folded", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  useLayout.setState({ listCollapsed: true });
  const wire = new RunWire();
  renderSection(<RunsRoute />, { client: wire.client });
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  await act(async () => vi.advanceTimersByTimeAsync(7000));
  expect(kinds(wire)).toEqual([]);
  await act(async () => useLayout.setState({ listCollapsed: false }));
  await waitFor(() => expect(kinds(wire)).toEqual(["recent"]));
  await act(async () => vi.advanceTimersByTimeAsync(3100));
  expect(kinds(wire)).toEqual(["recent", "recent"]);
});
