import { focusManager } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { StatusBar } from "../../shell/StatusBar";
import { resetWorkbench } from "../../workbench/store";
import { ProjectWire } from "../projects/test-wire";
import { RunChips } from "./RunChips";
import { SystemOverview } from "./SystemOverview";
import { usePortList } from "./systemMetrics";
import { runFixture } from "./test-wire";

vi.mock("@tanstack/react-router", () => ({ useNavigate: () => vi.fn() }));
afterEach(() => {
  focusManager.setFocused(undefined);
  vi.useRealTimers();
  vi.restoreAllMocks();
  resetWorkbench();
});

/** What `RunsRoute` reads of the port list. */
function ListRead() {
  usePortList();
  return null;
}
const list = (port: number) => ({
  items: [{ port, proto: "tcp", addr: "127.0.0.1", pid: null, process: null, startTimeMs: null, runId: "run-1" }],
  projectsUnavailable: false,
  containers: { state: "read", readMs: 1 },
});

test("one window reads the port list once every 3 seconds, and freshly only while the list shows", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  let visible = true;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => (visible ? "visible" : "hidden"));
  const wire = new ProjectWire();
  const tree = (view?: "ports" | "processes") => (
    <RpcProvider client={wire.client}>
      <StatusBar />
      <RunChips run={runFixture} />
      <ListRead />
      {view && <SystemOverview key={view} view={view} />}
    </RpcProvider>
  );
  const rendered = render(tree());
  const asked = () =>
    wire.requests("observe.port_list").map((request) => (request.params as { containers: string }).containers);
  const answer = (port: number) =>
    act(async () => {
      wire.reply("observe.port_list", list(port));
      // React Query tells its observers on a timer.
      await vi.advanceTimersByTimeAsync(1);
    });
  const pass = () => act(async () => vi.advanceTimersByTimeAsync(3100));
  const status = () => within(screen.getByRole("contentinfo")).getByRole("button", { name: /^포트/ });
  await waitFor(() => expect(asked()).toEqual(["recent"]));
  await answer(1000);
  await pass();
  expect(asked()).toEqual(["recent", "recent"]);
  await answer(1001);

  // Opened: one fresh read, and no recent one with it or after it.
  rendered.rerender(tree("ports"));
  expect(status()).toHaveTextContent("포트 1001");
  await waitFor(() => expect(asked()).toEqual(["recent", "recent", "now"]));
  expect(status()).toHaveTextContent("포트 1001");
  await answer(2000);
  expect(status()).toHaveTextContent("포트 2000");
  await pass();
  expect(asked()).toEqual(["recent", "recent", "now", "now"]);
  await answer(2001);

  // Closed: the last fresh answer stays until the next recent one.
  rendered.rerender(tree("processes"));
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
});
