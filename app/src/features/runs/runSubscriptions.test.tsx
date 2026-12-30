import { act, render, screen } from "@testing-library/react";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { RpcProvider } from "../../rpc/RpcProvider";
import { openTarget } from "../../workbench/open";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { ProjectWire } from "../projects/test-wire";
import { RunWire, runFixture } from "./test-wire";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

async function advance(ms = 1) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms);
  });
}

test("reopening a run after five seconds picks up the changed PID without a live event", async () => {
  const wire = new RunWire();
  resetWorkbench();
  renderSection(<></>, { client: wire.client });
  const show = (kind: "run" | "other") =>
    act(() => void openTarget(kind === "run" ? { kind, id: runFixture.id } : { kind: "container", id: "other" }));
  await advance();
  show("run");
  await act(async () => vi.dynamicImportSettled());
  await advance();
  await advance();
  expect(screen.getByText("PID 111")).toBeVisible();
  show("other");
  await act(async () => vi.dynamicImportSettled());
  wire.rev = "2";
  wire.selected = { ...runFixture, pid: 222 };
  wire.runs = [wire.selected];
  await advance(5000);
  expect(screen.getByText("컨테이너를 찾을 수 없습니다")).toBeVisible();
  const methods = ["runtime.get", "runtime.runs"];
  const counts = () => methods.map((method) => wire.requests(method).length);
  const before = counts();
  show("run");
  await advance();
  await advance();
  expect(screen.getByText("PID 222")).toBeVisible();
  expect(counts()).toEqual(before.map((n) => n + 1));
});

class ManualAck extends ProjectWire {
  override deliver(msg: unknown) {
    if (msg && typeof msg === "object" && "type" in msg && msg.type === "subscribed") return;
    super.deliver(msg);
  }
  ack(rev: string) {
    const { id } = this.sent.filter((msg) => msg.type === "subscribe").at(-1)!;
    super.deliver({ type: "subscribed", id, subId: id, rev });
  }
}

function Snapshot({ projectId }: { projectId: string }) {
  const detail = useRpcQuery("runtime.get", { runId: projectId });
  const schedules = useRpcQuery("runtime.schedules", { projectId });
  useTopicInvalidation("runtime.changed", [
    ["runtime.get"],
    ["runtime.get", { runId: projectId }],
    ["runtime.schedules", { projectId }],
  ]);
  return (
    <span>
      {detail.data?.rev}/{schedules.data?.items[0]?.id}
    </span>
  );
}

async function setup() {
  const wire = new ManualAck();
  const page = (projectId?: string) => (
    <RpcProvider client={wire.client}>{projectId && <Snapshot projectId={projectId} />}</RpcProvider>
  );
  const view = render(page());
  await advance();
  expect(wire.client.state).toBe("ready");
  const show = (projectId?: string) => view.rerender(page(projectId));
  show("p");
  await advance();
  const reply = async (rev: string, index: number) => {
    await act(async () => {
      wire.deliver({ type: "response", id: wire.request("runtime.get", index).id, result: { rev, run: runFixture } });
      wire.deliver({
        type: "response",
        id: wire.request("runtime.schedules", index).id,
        result: { items: [{ id: rev, cron: "0 0 * * *", last: null, next: null }] },
      });
    });
    await advance();
  };
  const counts = () => [wire.requests("runtime.get").length, wire.requests("runtime.schedules").length];
  expect(counts()).toEqual([1, 1]);
  return { wire, show, reply, counts };
}

test("a change after the first reply but before subscription ACK refreshes each matching key once", async () => {
  const { wire, reply, counts } = await setup();
  await reply("1", 0);
  expect(screen.getByText("1/1")).toBeVisible();
  await act(async () => wire.ack("2"));
  expect(counts()).toEqual([2, 2]);
  await reply("2", 1);
  expect(screen.getByText("2/2")).toBeVisible();
  expect(counts()).toEqual([2, 2]);
});

test("pre-ACK replies arriving last cannot replace a fresh snapshot even for unversioned schedules", async () => {
  const { wire, reply, counts } = await setup();
  await act(async () => wire.ack("1"));
  expect(counts()).toEqual([2, 2]);
  await reply("2", 1);
  await reply("1", 0);
  expect(screen.getByText("2/2")).toBeVisible();
  expect(counts()).toEqual([2, 2]);
});

test.each(["before", "after"])("closing a view just %s ACK does not restart inactive queries", async (when) => {
  const { wire, show, counts } = await setup();
  if (when === "after") act(() => wire.ack("2"));
  show();
  if (when === "before") act(() => wire.ack("2"));
  await advance();
  expect(counts()).toEqual([1, 1]);
  expect(wire.sent.at(-1)?.type).toBe("unsubscribe");
});

test("an event queued right behind the ACK shares the new read of cached data", async () => {
  const { wire, reply, counts } = await setup();
  await reply("1", 0);
  await act(async () => {
    wire.ack("2");
    const subId = wire.sent.find((msg) => msg.type === "subscribe")!.id;
    wire.deliver({ type: "event", subId, rev: "3", payload: { projectId: "p", rev: "3" } });
  });
  expect(counts()).toEqual([2, 2]);
  await reply("3", 1);
  expect(screen.getByText("3/3")).toBeVisible();
});

test("switching keys as the ACK arrives leaves the new request alone and skips inactive keys", async () => {
  const { wire, show, reply, counts } = await setup();
  await reply("1", 0);
  wire.ack("2");
  show("q");
  await advance();
  expect(counts()).toEqual([2, 2]);
  await act(async () => wire.ack("3"));
  expect(counts()).toEqual([3, 3]);
  await reply("3", 2);
  await reply("2", 1);
  expect(screen.getByText("3/3")).toBeVisible();
});

test.each(["method_not_found", "internal"])(
  "subscription error %s only refreshes on a successful retry",
  async (code) => {
    const { wire, reply, counts } = await setup();
    await reply("1", 0);
    const subscriptions = () => wire.sent.filter((msg) => msg.type === "subscribe");
    await act(async () => wire.deliver({ type: "response", id: subscriptions()[0]!.id, error: { code } }));
    await advance(1000);
    expect(counts()).toEqual([1, 1]);
    expect(subscriptions()).toHaveLength(code === "internal" ? 2 : 1);
    if (code === "internal") {
      await act(async () => wire.ack("2"));
      await reply("2", 1);
      expect(screen.getByText("2/2")).toBeVisible();
      expect(counts()).toEqual([2, 2]);
    }
  },
);

test("an equivalent key keeps its subscription and an inactive history refreshes only on enable", async () => {
  const wire = new ManualAck();
  function History({ enabled }: { enabled: boolean }) {
    const params = enabled ? { projectId: "p", limit: 1 } : { limit: 1, projectId: "p" };
    useRpcQuery("runtime.runs", params, { enabled });
    useTopicInvalidation("runtime.changed", [["runtime.runs", params]]);
    return null;
  }
  const page = (enabled?: boolean) => (
    <RpcProvider client={wire.client}>{enabled !== undefined && <History enabled={enabled} />}</RpcProvider>
  );
  const view = render(page());
  await advance();
  view.rerender(page(true));
  await act(async () => wire.reply("runtime.runs", { rev: "1", items: [runFixture] }));
  view.rerender(page(false));
  expect(wire.sent.filter((msg) => msg.type === "subscribe")).toHaveLength(1);
  await act(async () => wire.ack("2"));
  expect(wire.requests("runtime.runs")).toHaveLength(1);
  view.rerender(page(true));
  await advance();
  expect(wire.requests("runtime.runs")).toHaveLength(2);
  expect(wire.sent.filter((msg) => msg.type === "subscribe")).toHaveLength(1);
});

test("a rejected handshake cannot start queries or request subscriptions", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <Snapshot projectId="p" />
    </RpcProvider>,
  );
  act(() => wire.deliver({ type: "welcome", protocol: 2, version: "1.0.0-dev", daemonId: "other" }));
  await advance();
  expect(wire.client.state).toBe("versionMismatch");
  expect(wire.sent.map((msg) => msg.type)).toEqual(["hello"]);
});
