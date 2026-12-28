import { useQueryClient } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { Delegation } from "../../../rpc/gen/rpc";
import { invalidateIfNewer, useRpcQuery } from "../../../rpc/query";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { AGENT_KEYS } from "../AgentData";
import { StartWire } from "../start/start-wire";
import { chatTask, conversation } from "../test-fixtures";
import { useDelegation } from "./useDelegation";

test.each([false, true])("an open form checks only a conflict, including during another event (%s)", async (event) => {
  const wire = new StartWire({});
  const task = chatTask("p");
  const chat = conversation("p");
  const before: Delegation = {
    enabled: false,
    version: 0,
    used: 2,
    limit: 3,
    runningLimit: 2,
    link: "off",
    step: "edits",
    pairs: [],
    refused: null,
  };
  wire.answers["agents.delegation"] = () => ({ result: before });
  const { result } = renderHook(() => ({ form: useDelegation(task, chat), qc: useQueryClient() }), {
    wrapper: ({ children }) => <RpcProvider client={wire.client}>{children}</RpcProvider>,
  });
  await waitFor(() => expect(result.current.form.now?.used).toBe(2));
  wire.answers["agents.delegation"] = () => ({ result: { ...before, version: 1, used: 3 } });
  for (const revision of ["8", "9", "10"]) {
    await act(async () => invalidateIfNewer(result.current.qc, AGENT_KEYS, revision));
  }
  expect(wire.requests("agents.delegation")).toHaveLength(1);
  expect(result.current.form.now?.version).toBe(0);
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.delegation_changed", detail: { version: 1 } },
  });
  if (event) delete wire.answers["agents.delegation"];
  let saved!: Promise<boolean>;
  await act(async () => {
    saved = result.current.form.save(false, []);
  });
  await waitFor(() => expect(wire.requests("agents.delegation")).toHaveLength(2));
  await act(async () => {
    if (event) {
      await invalidateIfNewer(result.current.qc, AGENT_KEYS, "11");
      const request = wire.requests("agents.delegation")[1]!;
      wire.deliver({ type: "response", id: request.id, result: { ...before, version: 1, used: 3 } });
    }
    expect(await saved).toBe(false);
  });
  expect(wire.requests("agents.delegation")).toHaveLength(2);
  expect(result.current.form.now).toMatchObject({ version: 1, used: 3 });
});

test("an older header read cannot undo the confirmed version after a conflict", async () => {
  const wire = new StartWire({});
  const task = chatTask("held");
  const chat = conversation(task.id, { delegates: true });
  const initial = { version: 2, enabled: false, pairs: [], used: 1, limit: 3, runningLimit: 2, link: "off" };
  wire.answers["agents.delegation"] = () => ({ result: initial });
  const { result } = renderHook(
    () => ({ form: useDelegation(task, chat), header: useRpcQuery("agents.delegation", { id: task.id }) }),
    { wrapper: ({ children }) => <RpcProvider client={wire.client}>{children}</RpcProvider> },
  );
  await waitFor(() => expect(result.current.form.now?.version).toBe(2));
  delete wire.answers["agents.delegation"];
  const before = wire.requests("agents.delegation").length;
  const pending = result.current.header.refetch();
  await waitFor(() => expect(wire.requests("agents.delegation")).toHaveLength(before + 1));
  const id = wire.requests("agents.delegation")[before]!.id;
  wire.answers["agents.set_delegation"] = () => ({
    error: { code: "agents.delegation_changed", detail: { version: 3 } },
  });
  wire.answers["agents.delegation"] = () => ({ result: { ...initial, version: 3, enabled: true } });
  await act(async () => {
    expect(await result.current.form.save(false, [])).toBe(false);
  });
  expect(result.current.form.now?.version).toBe(3);
  await act(async () => {
    wire.deliver({ type: "response", id, result: initial });
    expect((await pending).data).toMatchObject({ version: 3, enabled: true });
  });
  await act(async () => {
    wire.answers["agents.delegation"] = () => ({ result: { ...initial, version: 3, enabled: true, used: 2 } });
    expect((await result.current.header.refetch()).data?.used).toBe(2);
  });
});
