import { RpcError } from "../../../rpc/client";
import type { DatabaseDefinition } from "../../../rpc/gen/rpc";
import { NotesWire } from "../test-wire";
import { applyDefinition } from "./definitionChange";

const at = { path: "ops.md", id: "ops", rev: "1" };
const change = { kind: "remove_view", id: "old" } as const;
const definition: DatabaseDefinition = { id: "ops", rev: "3", fieldsRev: "a", fields: [], views: [] };
let wire: NotesWire;
const send = (rev = "1") =>
  applyDefinition(wire.client, { ...at, rev }, change, (d) => !d.views.some((v) => v.id === "old"));
const writes = () => wire.requests("notes.database_update");
beforeEach(async () => {
  wire = new NotesWire();
  wire.client.start();
  await Promise.resolve();
  wire.handlers["notes.database_update"] = () => ({ definition });
});
afterEach(() => wire.client.stop());
test("one update, no verification read for a known success", async () => {
  expect(await send()).toEqual({ ok: true, definition });
  expect(writes()).toEqual([{ ...at, change }]);
  expect(wire.requests("notes.database_view")).toHaveLength(0);
});
test("changed waits for a second press with the new revision", async () => {
  wire.handlers["notes.database_update"] = ({ rev }) => {
    if (rev === "1") throw new RpcError("notes.state_changed", { what: "definition", current: null });
    return { definition };
  };
  expect(await send()).toMatchObject({ ok: false, changed: true });
  expect(writes()).toHaveLength(1);
  expect(await send("2")).toEqual({ ok: true, definition });
  expect(writes().map((p) => p.rev)).toEqual(["1", "2"]);
});
test("a holder that did not reply has its own explanation", async () => {
  wire.handlers["notes.database_update"] = () => {
    throw new RpcError("notes.open_unsaved");
  };
  expect(await send()).toEqual({
    ok: false,
    changed: false,
    text: "이 노트를 편집하는 창이 답하지 않았습니다. 그 창에서 저장한 뒤 다시 시도해 주세요.",
  });
  expect(writes()).toHaveLength(1);
});
test.each(["saved", "absent", "unknown", "other"])("lost answer, %s, read only the same page", async (state) => {
  wire.handlers["notes.database_update"] = () => {
    throw new RpcError("internal");
  };
  wire.handlers["notes.database_view"] = () => {
    if (state === "unknown") throw new RpcError("notes.busy");
    return {
      ...at,
      definition: {
        ...definition,
        id: state === "other" ? "x" : "ops",
        views: state === "absent" ? [{ id: "old" }] : [],
      },
    };
  };
  const result = await send();
  expect(writes()).toHaveLength(1);
  expect(wire.requests("notes.database_view")).toEqual([
    { at: { by: "path", path: at.path }, view: null, cursor: null },
  ]);
  if (state === "saved") expect(result).toEqual({ ok: true, definition });
  else
    expect(result).toEqual({
      ok: false,
      changed: false,
      text: state === "absent" ? "적용하지 못했습니다." : "저장됐는지 확인하지 못했습니다.",
    });
});
