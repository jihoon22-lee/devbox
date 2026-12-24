import { act, cleanup, render, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { AgentDataProvider } from "../agents/AgentData";
import { task } from "../agents/test-fixtures";
import { ProjectWire } from "../projects/test-wire";
import { AttentionBridge } from "./AttentionBridge";
import { useNotifications } from "./store";

afterEach(() => {
  cleanup();
  useNotifications.getState().clear();
  document.title = "Devbox";
});

test("a notice carries the place of its request, whether it was heard of live or read later", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AttentionBridge />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const missed = { kind: "input", message: "Bash", atMs: 1000, seq: 1, request: 4 };
  await act(async () =>
    wire.reply("agents.list", {
      rev: "1",
      items: [{ ...task("missed", "waiting"), attention: missed }, task("live", "waiting"), task("plain", "waiting")],
    }),
  );
  const { id: subId } = wire.sent.find((message) => message.topic === "agents.attention")!;
  const event = (rev: string, payload: object) => act(async () => wire.deliver({ type: "event", subId, rev, payload }));
  await event("2", { id: "live", state: "waiting", message: "Bash", atMs: 2000, seq: 2, request: 0 });
  await event("3", { id: "plain", state: "waiting", message: "Bash", atMs: 3000, seq: 3 });
  const place = (id: string) => useNotifications.getState().items.find(({ key }) => key === `agent:${id}`);
  await waitFor(() => expect(place("missed")).toMatchObject({ request: 4 }));
  expect(place("live")).toMatchObject({ request: 0 });
  expect(place("plain")).toBeDefined();
  expect(place("plain")?.request).toBeUndefined();
  // The next thing the task waits for has no request: the notice leads to the earlier one no more.
  await event("4", { id: "live", state: "waiting", message: "done", atMs: 4000, seq: 4 });
  expect(place("live")?.request).toBeUndefined();
});
