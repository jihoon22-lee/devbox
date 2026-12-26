import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { RpcError } from "../../../rpc/client";
import type { DatabaseView, Row } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { NotesWire } from "../test-wire";
import { useDatabase } from "./useDatabase";

afterEach(cleanup);

function pending() {
  let resolve!: (value: DatabaseView) => void;
  const promise = new Promise<DatabaseView>((done) => {
    resolve = done;
  });
  return { resolve, promise };
}
const method = "notes.database_view";
const row = (id: string): Row => ({ id, title: id, path: id + ".md", rev: null, cells: {}, problem: null });
function page(id: string, nextCursor: string | null = null): DatabaseView {
  return {
    rev: "1",
    path: "ops.md",
    id: "ops",
    title: "운영",
    view: "all",
    definition: {
      id: "ops",
      rev: "a",
      fieldsRev: "a",
      fields: [],
      views: [{ id: "all", name: "전체", type: "table", columns: [], filters: [], sort: [] }],
    },
    problem: null,
    groups: [{ option: null, count: 3, rows: [row(id)], nextCursor }],
    count: 3,
    total: 3,
    incomplete: null,
  };
}
const show = (wire: NotesWire) =>
  renderHook(({ path, view }: { path: string; view?: string }) => useDatabase(path, view), {
    initialProps: { path: "ops.md", view: undefined as string | undefined },
    wrapper: ({ children }: { children: ReactNode }) => <RpcProvider client={wire.client}>{children}</RpcProvider>,
  });
async function change(wire: NotesWire, databases: boolean, rev = "2") {
  await act(async () => wire.emit("notes.changed", { rev, paths: [], databases }, rev));
}
async function loaded() {
  const wire = new NotesWire();
  wire.handlers[method] = ({ cursor }) =>
    cursor === "2" ? page("C") : cursor === "1" ? page("B", "2") : page("A", "1");
  const hook = show(wire);
  const ids = () => hook.result.current.loaded?.groups[0]?.rows.map((row) => row.id);
  await waitFor(() => expect(ids()).toEqual(["A"]));
  expect(wire.requests(method).at(-1)).toEqual({ at: { by: "path", path: "ops.md" }, cursor: null, view: null });
  for (const n of [2, 3]) {
    act(() => hook.result.current.more(null));
    await waitFor(() => expect(ids()).toHaveLength(n));
  }
  wire.sent = [];
  return { ...hook, wire, ids };
}
test("ten unrelated changes do nothing, a database change replaces three pages together", async () => {
  const { wire, ids } = await loaded();
  for (let n = 0; n < 10; n++) await change(wire, false, String(n + 2));
  expect(wire.requests(method)).toHaveLength(0);
  const last = pending();
  wire.handlers[method] = ({ cursor }) =>
    cursor === "2" ? last.promise : cursor === "1" ? page("E", "2") : page("D", "1");
  await change(wire, true, "12");
  await waitFor(() => expect(wire.requests(method)).toHaveLength(3));
  expect(ids()).toEqual(["A", "B", "C"]);
  last.resolve(page("F"));
  await waitFor(() => expect(ids()).toEqual(["D", "E", "F"]));
});
test("a stale cursor starts over but three stale cursors keep the former rows", async () => {
  const { wire, ids, result } = await loaded();
  let stale = 1;
  wire.handlers[method] = ({ cursor }) => {
    if (cursor && stale-- > 0) throw new RpcError("notes.stale_cursor");
    return cursor === "2" ? page("F") : cursor === "1" ? page("E", "2") : page("D", "1");
  };
  await change(wire, true);
  await waitFor(() => expect(ids()).toEqual(["D", "E", "F"]));
  expect(wire.requests(method).map((p) => p.cursor)).toEqual([null, "1", null, "1", "2"]);
  stale = 3;
  wire.sent = [];
  await act(async () => expect(await result.current.reload()).toBeNull());
  await waitFor(() => expect(result.current.error?.code).toBe("notes.stale_cursor"));
  expect(wire.requests(method)).toHaveLength(6);
  expect(ids()).toEqual(["D", "E", "F"]);
});
test("a failed refresh keeps the previous rows", async () => {
  const { wire, ids, result } = await loaded();
  wire.handlers[method] = () => {
    throw new RpcError("internal");
  };
  await change(wire, true);
  await waitFor(() => expect(result.current.error?.code).toBe("internal"));
  expect(ids()).toEqual(["A", "B", "C"]);
});
test.each(["path", "view"])("late replies cannot replace another %s", async (dimension) => {
  const { wire, ids, rerender } = await loaded();
  const late = pending();
  const path = dimension === "path" ? "other.md" : "ops.md";
  const view = dimension === "view" ? "new" : undefined;
  const fresh = page("new");
  fresh.path = path;
  if (view) {
    fresh.view = view;
    fresh.definition!.views[0]!.id = view;
  }
  wire.handlers[method] = ({ at, view: asked }) =>
    (at as { path: string }).path === path && asked === (view ?? null) ? fresh : late.promise;
  await change(wire, true);
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  rerender({ path, view });
  await waitFor(() => expect(ids()).toEqual(["new"]));
  await act(async () => late.resolve(page("old")));
  expect(ids()).toEqual(["new"]);
});

test("a board refresh respects the separate depth and order of its groups", async () => {
  const wire = new NotesWire();
  const first = page("a", "next");
  first.groups[0]!.option = "todo";
  first.groups.push({ option: null, count: 1, rows: [row("rest")], nextCursor: null });
  const next = page("b");
  next.groups[0]!.option = "todo";
  wire.handlers[method] = ({ cursor }) => (cursor ? next : first);
  const { result } = show(wire);
  await waitFor(() => expect(result.current.loaded?.groups).toHaveLength(2));
  wire.sent = [];
  act(() => result.current.more("todo"));
  await waitFor(() => expect(result.current.loaded?.groups[0]?.rows).toHaveLength(2));
  await change(wire, true);
  await waitFor(() => expect(wire.requests(method).map((p) => p.cursor)).toEqual(["next", null, "next"]));
  await waitFor(() => expect(result.current.loading).toBe(false));
  expect(result.current.loaded?.groups.map((g) => g.rows.map((r) => r.id))).toEqual([["a", "b"], ["rest"]]);
  expect(result.current.loaded?.answer.groups[0]?.rows).toHaveLength(1);
});

test("a limit on the next page is shown without retrying a cursor", async () => {
  const wire = new NotesWire();
  wire.handlers[method] = ({ cursor }) =>
    cursor
      ? {
          ...page("B"),
          groups: [],
          definition: null,
          view: null,
          problem: { kind: "limit" },
        }
      : page("A", "next");
  const { result } = show(wire);
  await waitFor(() => expect(result.current.loaded).toBeDefined());
  act(() => result.current.more(null));
  await waitFor(() => expect(result.current.loaded?.answer.problem?.kind).toBe("limit"));
  expect(wire.requests(method)).toHaveLength(2);
});
