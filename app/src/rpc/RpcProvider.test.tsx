import { act, render } from "@testing-library/react";
import { Profiler, StrictMode } from "react";
import { ProjectWire } from "../features/projects/test-wire";
import { useConnection } from "./connection";
import { RpcProvider, useRpcSession } from "./RpcProvider";

// Release each handshake step separately, including a replacement daemon.
class DelayedWelcome extends ProjectWire {
  override deliver(message: unknown) {
    if (
      message &&
      typeof message === "object" &&
      "type" in message &&
      (message.type === "welcome" || message.type === "subscribed")
    )
      return;
    super.deliver(message);
  }

  welcome(daemonId = "one") {
    super.deliver({ type: "welcome", protocol: 1, version: "1.0.0-dev", daemonId });
  }

  ack() {
    const sub = this.sent.filter((msg) => msg.type === "subscribe" && msg.topic === "projects.changed").at(-1)!;
    super.deliver({ type: "subscribed", id: sub.id, subId: sub.id, rev: "1" });
  }
}

test("the session commits once while waiting for Welcome and again for each state or generation change", async () => {
  const wire = new DelayedWelcome();
  const client = wire.client;
  const commits: ReturnType<typeof useRpcSession>[] = [];
  function Consumer() {
    const session = useRpcSession();
    return (
      <Profiler id="session" onRender={() => commits.push(session)}>
        {session.state}
      </Profiler>
    );
  }
  // Keep the child element stable to isolate context updates from ordinary parent renders.
  const child = <Consumer />;
  const tree = () => (
    <StrictMode>
      <RpcProvider client={client}>{child}</RpcProvider>
    </StrictMode>
  );
  const view = render(tree());
  expect(wire.sent.at(-1)?.type).toBe("hello");
  const mounted = commits.length;
  view.rerender(tree());
  expect({ mounted, afterParentRender: commits.length }).toEqual({ mounted: 1, afterParentRender: 1 });

  const initial = commits[0]!;
  const resync = vi.fn(() => initial.restoring);
  const off = client.subscribe("projects.changed", () => {}, resync);
  await act(async () => wire.close());
  expect(useConnection.getState().failedAttempts).toBe(1);
  await act(async () => {
    wire.connect();
    wire.welcome();
    wire.ack();
  });
  expect(useConnection.getState()).toMatchObject({ failedAttempts: 0, welcomeCount: 1 });
  await act(async () => wire.close());
  await act(async () => {
    wire.connect();
    wire.welcome("two");
  });
  await act(async () => wire.ack());
  expect(commits.map(({ state, generation }) => [state, generation])).toEqual([
    ["connecting", 0],
    ["ready", 0],
    ["reconnecting", 0],
    ["reconnecting", 1],
    ["ready", 1],
  ]);
  expect(resync).toHaveReturnedWith(true);
  expect(initial.restoring).toBe(false);
  off();
});
