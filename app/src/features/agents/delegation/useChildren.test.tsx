import { act, renderHook, waitFor } from "@testing-library/react";
import { rpcWrapper } from "../chat/testing";
import { StartWire } from "../start/start-wire";
import { child, group } from "./test-children";
import { useChildren } from "./useChildren";

test("four conversations that never delegated ask nothing", async () => {
  const wire = new StartWire({});
  renderHook(
    () => [useChildren("a", false), useChildren("b", false), useChildren("c", false), useChildren("d", false)],
    { wrapper: rpcWrapper(wire) },
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(wire.requests("agents.children")).toHaveLength(0);
});
test("child events share one refresh and a parent event brings link, refusal and news", async () => {
  const wire = new StartWire({});
  const data = group(child());
  wire.answers["agents.children"] = () => ({ result: data });
  const hook = renderHook(() => [useChildren("p", true), useChildren("p", true)], { wrapper: rpcWrapper(wire) });
  await waitFor(() => expect(hook.result.current[0]).toEqual(data));
  let rev = 0;
  const change = (id: string) =>
    act(() => {
      for (const sub of wire.sent.filter((m) => m.topic === "agents.changed" && m.type === "subscribe")) {
        const n = String(++rev);
        wire.deliver({ type: "event", subId: sub.id, rev: n, payload: { rev: n, id } });
      }
    });
  for (let i = 0; i < 10; i++) change("t1");
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(2));
  const next = {
    ...data,
    link: "missing",
    news: [{ task: "t1", number: 1, what: "finished", id: 2, atMs: 1 }],
    refused: { name: "검토", atMs: 1, why: { kind: "permission" } },
  };
  wire.answers["agents.children"] = () => ({ result: next });
  change("p");
  await waitFor(() => expect(hook.result.current).toEqual([next, next]));
  expect(wire.requests("agents.children")).toHaveLength(3);
});
