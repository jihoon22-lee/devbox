import { act, cleanup, render, screen } from "@testing-library/react";
import { ProjectWire } from "../features/projects/test-wire";
import type { Overview, OverviewQuery, Topics } from "./gen/rpc";
import { pacersOf, useRpcQuery, useTopicInvalidation } from "./query";
import { RpcProvider, useRpcSession } from "./RpcProvider";

class Wire extends ProjectWire {
  override deliver(msg: unknown) {
    if (msg && typeof msg === "object" && "type" in msg && msg.type === "subscribed") return;
    super.deliver(msg);
  }
  subscription(topic: keyof Topics) {
    return this.sent.filter((msg) => msg.topic === topic).at(-1)?.id;
  }
  async ack(topic: keyof Topics = "runtime.changed") {
    const id = this.subscription(topic);
    await step(() => super.deliver({ type: "subscribed", id, subId: id, rev: "1" }));
  }
  async event(rev: string, topic: keyof Topics = "runtime.changed") {
    await step(() =>
      this.deliver({ type: "event", subId: this.subscription(topic), rev, payload: { projectId: "p", rev } }),
    );
  }
  reads() {
    return this.requests("runtime.overview").length;
  }
  cancels() {
    return this.sent.filter((msg) => msg.type === "cancel").length;
  }
  async answer(rev: string) {
    const result: Overview = { rev, readMs: 1, rows: [], unavailable: [] };
    await step(() => this.reply("runtime.overview", result));
  }
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

async function step(action?: () => void, ms = 1) {
  await act(async () => {
    action?.();
    await vi.advanceTimersByTimeAsync(ms);
  });
}
const wait = (ms: number) => step(undefined, ms);

const query: OverviewQuery = { scope: { kind: "all" }, text: null, kinds: [], states: [], cursor: null };
const keys = [["runtime.overview", query]] as const;
let qc: ReturnType<typeof useRpcSession>["qc"];

function Screen({ enabled = true }: { enabled?: boolean }) {
  qc = useRpcSession().qc;
  const overview = useRpcQuery("runtime.overview", query, { enabled });
  return <span>rev {overview.data?.rev}</span>;
}
function Watch({ topic = "runtime.changed" }: { topic?: keyof Topics }) {
  useTopicInvalidation(topic, keys, { paced: true });
  return null;
}

async function mount(body: React.ReactNode) {
  const wire = new Wire();
  const page = (body: React.ReactNode) => <RpcProvider client={wire.client}>{body}</RpcProvider>;
  const view = render(page(null));
  await step();
  view.rerender(page(body));
  await step();
  return { wire, show: (body: React.ReactNode) => view.rerender(page(body)) };
}
/** The first read and the read its subscription ACK asks for, both answered at revision 1. */
async function settled(body: React.ReactNode) {
  const view = await mount(body);
  await view.wire.ack();
  await view.wire.answer("1");
  await view.wire.answer("1");
  await wait(2_000);
  expect(view.wire.reads()).toBe(2);
  return view;
}

const page = (
  <>
    <Screen />
    <Watch />
  </>
);

test("changes during a two second read cancel nothing and the answers reach the screen", async () => {
  const { wire } = await settled(page);
  for (let rev = 2; rev <= 21; rev++) {
    await wire.event(String(rev));
    await wait(99);
  }
  expect(wire.reads()).toBe(3);
  await wire.answer("10");
  expect(screen.getByText("rev 10")).toBeVisible();
  expect(wire.reads()).toBe(4);
  await wire.answer("21");
  expect(screen.getByText("rev 21")).toBeVisible();
  await wait(5_000);
  expect(wire.reads()).toBe(4);
  expect(wire.cancels()).toBe(0);
});

test("a change during the first read is read once more after its answer", async () => {
  const off = (
    <>
      <Screen enabled={false} />
      <Watch />
    </>
  );
  // Confirmed while nothing reads, so that only the event can ask for a second read.
  const { wire, show } = await mount(off);
  await wire.ack();
  await wait(2_000);
  show(page);
  await step();
  expect(wire.reads()).toBe(1);
  await wire.event("2");
  await wait(2_000);
  expect(wire.reads()).toBe(1);
  await wire.answer("1");
  await wait(1_000);
  expect(wire.reads()).toBe(2);
  await wire.answer("2");
  expect(screen.getByText("rev 2")).toBeVisible();
  await wait(5_000);
  expect(wire.reads()).toBe(2);
  expect(wire.cancels()).toBe(0);
});

test("changes of two topics share one pacer and never run two reads at once", async () => {
  const { wire } = await settled(
    <>
      <Screen />
      <Watch />
      <Watch topic="projects.changed" />
    </>,
  );
  expect(pacersOf(qc, ["runtime.overview"])).toHaveLength(1);
  await wire.ack("projects.changed");
  await wire.event("2");
  await wire.event("2", "projects.changed");
  await wait(2_000);
  await wire.event("3", "projects.changed");
  expect(wire.reads()).toBe(3);
  await wire.answer("3");
  expect(wire.reads()).toBe(4);
  await wire.answer("3");
  await wait(5_000);
  expect(wire.reads()).toBe(4);
  expect(wire.cancels()).toBe(0);
});

test("an event no newer than the answer reads nothing, and a reconnect reads once", async () => {
  const { wire } = await settled(page);
  await wire.event("1");
  await wait(2_000);
  expect(wire.reads()).toBe(2);
  await step(() => wire.close());
  await step(() => wire.connect());
  await wire.ack();
  expect(wire.reads()).toBe(3);
  await wire.answer("1");
  await wait(5_000);
  expect(wire.reads()).toBe(3);
});

test("a resync reads at once without waiting for the interval", async () => {
  const { wire } = await settled(page);
  await wire.event("2");
  await wire.answer("2");
  await step(() => wire.deliver({ type: "resync", subId: wire.subscription("runtime.changed") }));
  expect(wire.reads()).toBe(4);
});

test("a change while the screen is not reading is read when it reads again", async () => {
  const { wire, show } = await settled(page);
  show(
    <>
      <Screen enabled={false} />
      <Watch />
    </>,
  );
  await wire.event("2");
  await wait(2_000);
  expect(wire.reads()).toBe(2);
  show(page);
  await step();
  expect(wire.reads()).toBe(3);
});

test("the pacer leaves with its last subscription and does not start the read it was holding", async () => {
  const { wire, show } = await settled(page);
  await wire.event("2");
  await wire.answer("2");
  await wire.event("3");
  expect(wire.reads()).toBe(3);
  show(<Screen />);
  await wait(5_000);
  expect(wire.reads()).toBe(3);
  expect(pacersOf(qc, ["runtime.overview"])).toHaveLength(0);
});

test("now() from pacersOf during a read it did not start reads again after the answer", async () => {
  const { wire } = await mount(page);
  await step(() => {
    for (const paced of pacersOf(qc, ["runtime.overview"])) paced.now();
  });
  expect(wire.reads()).toBe(1);
  await wire.answer("1");
  expect(wire.reads()).toBe(2);
  expect(wire.cancels()).toBe(0);
});

test("a change during a read the pacer did not start is read once more after its answer", async () => {
  const { wire } = await settled(page);
  // As an interval does: the read is already running when the change arrives.
  await step(() => void qc.refetchQueries({ queryKey: ["runtime.overview"] }));
  await wire.event("2");
  await wait(2_000);
  expect(wire.reads()).toBe(3);
  await wire.answer("1");
  expect(wire.reads()).toBe(4);
  await wire.answer("2");
  expect(screen.getByText("rev 2")).toBeVisible();
  expect(wire.cancels()).toBe(0);
});

const off = (
  <>
    <Screen enabled={false} />
    <Watch />
  </>
);

test.each(["the pacer's own read", "a read the pacer did not start"])(
  "a change during %s is not lost when the screen stops reading before it ends",
  async (reader) => {
    const { wire, show } = await settled(page);
    if (reader !== "the pacer's own read") {
      await step(() => void qc.refetchQueries({ queryKey: ["runtime.overview"] }));
    } else await wire.event("2");
    await wire.event("3");
    expect(wire.reads()).toBe(3);
    show(off);
    await wire.answer("1");
    await wait(2_000);
    expect(wire.reads()).toBe(3);
    show(page);
    await step();
    expect(wire.reads()).toBe(4);
  },
);

function Scoped({ id }: { id: string }) {
  const scoped: OverviewQuery = { ...query, scope: { kind: "project", id } };
  useRpcQuery("runtime.overview", scoped);
  useTopicInvalidation("runtime.changed", [["runtime.overview", scoped]], { paced: true });
  return null;
}

test("a key that joins an already registered topic is read once", async () => {
  // Another screen holds the topic, so the switch does not register it anew.
  const holder = <Watch />;
  const { wire, show } = await mount(
    <>
      {holder}
      <Scoped id="a" />
    </>,
  );
  await wire.ack();
  await wire.answer("1");
  await wire.answer("1");
  await wait(2_000);
  const before = wire.reads();
  show(
    <>
      {holder}
      <Scoped id="b" />
    </>,
  );
  await step();
  await wire.answer("1");
  await wait(5_000);
  expect(wire.reads()).toBe(before + 1);
});
