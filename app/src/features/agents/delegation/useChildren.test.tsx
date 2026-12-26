import { act, renderHook, waitFor } from "@testing-library/react";
import { rpcWrapper } from "../chat/testing";
import { StartWire } from "../start/start-wire";
import { call, child, group } from "./test-children";
import { useChildren, useChildTitle } from "./useChildren";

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

test("reviewed an event during discovery refreshes a newly found child", async () => {
  const wire = new StartWire({});
  const hook = renderHook(() => useChildren("p", true), { wrapper: rpcWrapper(wire) });
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(1));
  const sub = wire.sent.find((m) => m.topic === "agents.changed")!;
  await act(async () => {
    wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2", id: "t1" } });
    wire.reply("agents.children", group(child()));
  });
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(2));
  await act(async () => wire.reply("agents.children", group(child("waiting"))));
  await waitFor(() => expect(hook.result.current?.children[0]?.state).toBe("waiting"));
});

test("reviewed a title renders only for a changed name", async () => {
  const wire = new StartWire({});
  const item = call("child_status");
  const renders = vi.fn();
  const data = group(child());
  wire.answers["agents.children"] = () => ({ result: data });
  const { useQueryClient } = await import("@tanstack/react-query");
  const hook = renderHook(
    () => {
      const qc = useQueryClient();
      const title = useChildTitle(item, "p", true);
      renders(title);
      return { title, qc };
    },
    { wrapper: rpcWrapper(wire) },
  );
  await waitFor(() => expect(hook.result.current.title).toBe("맡긴 작업 확인 · 검토"));
  renders.mockClear();
  const key = ["agents.children", { id: "p" }];
  await act(async () =>
    hook.result.current.qc.setQueryData(key, {
      ...data,
      refused: { name: "시험", why: { kind: "permission" }, atMs: 1 },
    }),
  );
  expect(renders).not.toHaveBeenCalled();
  await act(async () => hook.result.current.qc.setQueryData(key, group(child("running", 1, { name: "문서" }))));
  await waitFor(() => expect(hook.result.current.title).toBe("맡긴 작업 확인 · 문서"));
  expect(renders).toHaveBeenCalledOnce();
});
