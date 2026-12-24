import { vi } from "vitest";
import { type RpcClient, RpcError } from "./client";
import type { DefinitionList, Overview, OverviewQuery } from "./gen/rpc";
import { shareRuntimeList } from "./revisions";
import { readOverview, readRuntimeList } from "./runtimePages";

const page = (rev: string, more = false): DefinitionList => ({
  rev,
  defs: [],
  shadowed: [],
  runs: [],
  trust: "not_required",
  nextCursor: more ? { id: "last", shadowed: false } : null,
});
test("collects later definition pages without losing page-specific runs", async () => {
  const first = page("1", true),
    last = page("1");
  first.defs = [
    {
      source: "thisPc",
      def: { kind: "schedule", id: "first", task: "t", cron: "* * * * *", tz: null, missed: "skip" },
    },
  ];
  last.defs = [{ ...first.defs[0]!, def: { ...first.defs[0]!.def, id: "later" } }];
  const call = vi.fn().mockResolvedValueOnce(first).mockResolvedValueOnce(last);
  const signal = new AbortController().signal;
  const result = await readRuntimeList({ call } as unknown as RpcClient, { projectId: "p", cursor: null }, signal);
  expect(result.defs.map((d) => d.def.id)).toEqual(["first", "later"]);
  expect(result.nextCursor).toBeNull();
  expect(call).toHaveBeenLastCalledWith("runtime.list", { projectId: "p", cursor: first.nextCursor }, { signal });
});
test("restarts a drifting snapshot and bounds unstable/repeated cursors", async () => {
  const call = vi
    .fn()
    .mockResolvedValueOnce(page("1", true))
    .mockResolvedValueOnce(page("2"))
    .mockResolvedValueOnce(page("3"));
  expect(
    (
      await readRuntimeList(
        { call } as unknown as RpcClient,
        { projectId: "p", cursor: null },
        new AbortController().signal,
      )
    ).rev,
  ).toBe("3");
  const loop = vi.fn().mockResolvedValue(page("1", true));
  await expect(
    readRuntimeList(
      { call: loop } as unknown as RpcClient,
      { projectId: "p", cursor: null },
      new AbortController().signal,
    ),
  ).rejects.toMatchObject({ code: "runtime.invalid_cursor" });
  expect(loop).toHaveBeenCalledTimes(2);
  const drifting = vi.fn().mockImplementation(async () => page(String(drifting.mock.calls.length), true));
  await expect(
    readRuntimeList(
      { call: drifting } as unknown as RpcClient,
      { projectId: "p", cursor: null },
      new AbortController().signal,
    ),
  ).rejects.toMatchObject({ code: "runtime.invalid_cursor" });
  expect(drifting).toHaveBeenCalledTimes(6);
});

test("authoritative runtime list at the saved revision replaces partial cache trust and runs, lower revision cannot", () => {
  const partial = { ...page("3"), trust: "approval_required" as const };
  const authoritative = { ...page("3"), trust: "approved" as const };
  expect(shareRuntimeList(partial, authoritative)).toEqual(authoritative);
  expect(shareRuntimeList(authoritative, page("2"))).toBe(authoritative);
});

const query: OverviewQuery = { scope: { kind: "all" }, text: null, kinds: [], states: [], cursor: null };
const overview = (from: number, count: number, more = false): Overview => ({
  rev: "1",
  readMs: 1,
  unavailable: [],
  rows: Array.from({ length: count }, (_, i) => ({
    owner: { kind: "project", id: "p" },
    group: "task",
    id: `task${from + i}`,
    definition: { state: "gone" },
    others: [],
    otherCount: 0,
  })),
  ...(more ? { nextCursor: { snapshot: "s", offset: from + count } } : {}),
});
const read = (call: unknown) => readOverview({ call } as unknown as RpcClient, query, new AbortController().signal);

test("gives all overview pages as one answer", async () => {
  const first = overview(0, 256, true);
  const call = vi.fn().mockResolvedValueOnce(first).mockResolvedValueOnce(overview(256, 44));
  const result = await read(call);
  expect(result.rows).toHaveLength(300);
  expect(result.rows.at(-1)?.id).toBe("task299");
  expect(result.nextCursor).toBeUndefined();
  expect(call).toHaveBeenLastCalledWith(
    "runtime.overview",
    { ...query, cursor: first.nextCursor },
    { signal: expect.any(AbortSignal) },
  );
});
test("starts the overview again from the first page on an invalid cursor, three times at most", async () => {
  const expired = new RpcError("runtime.invalid_cursor");
  const call = vi
    .fn()
    .mockResolvedValueOnce(overview(0, 256, true))
    .mockRejectedValueOnce(expired)
    .mockResolvedValueOnce(overview(0, 2));
  expect((await read(call)).rows).toHaveLength(2);
  expect(call.mock.calls[2]?.[1]).toEqual(query);
  const always = vi.fn().mockImplementation(async (_method, params: OverviewQuery) => {
    if (params.cursor) throw expired;
    return overview(0, 256, true);
  });
  await expect(read(always)).rejects.toMatchObject({ code: "runtime.invalid_cursor" });
  expect(always).toHaveBeenCalledTimes(6);
  const other = vi.fn().mockRejectedValue(new RpcError("internal"));
  await expect(read(other)).rejects.toMatchObject({ code: "internal" });
  expect(other).toHaveBeenCalledTimes(1);
});
test("an overview at the same revision with other unavailable owners replaces the earlier one", () => {
  const before = overview(0, 1);
  const after: Overview = {
    ...before,
    unavailable: [{ owner: { kind: "project", id: "q" }, reason: { kind: "config" } }],
  };
  expect(shareRuntimeList(before, after)).toEqual(after);
});

test("an overview cursor that repeats ends in the cursor error", async () => {
  const call = vi.fn().mockResolvedValue({
    rev: "1",
    readMs: 1,
    rows: [],
    unavailable: [],
    nextCursor: { snapshot: "s", offset: 1 },
  });
  await expect(read(call)).rejects.toMatchObject({ code: "runtime.invalid_cursor" });
  // Two pages show the repeat; three attempts.
  expect(call).toHaveBeenCalledTimes(6);
});
