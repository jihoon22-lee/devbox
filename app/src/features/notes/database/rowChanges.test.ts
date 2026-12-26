import { RpcError } from "../../../rpc/client";
import type { Field } from "../../../rpc/gen/rpc";
import { useToasts } from "../../../ui";
import { memoryJournal } from "../../documents/offlineJournal";
import { useDocuments } from "../../documents/store";
import { revOf } from "../../documents/test-daemon";
import { noteKey } from "../notePaths";
import { NotesWire } from "../test-wire";
import { once } from "./once";
import { changeValue, dropChange, keepInvalid, repairChange, retryChange, useRowChanges } from "./rowChanges";

function pending<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { resolve, promise };
}
const field: Field = {
  key: "state",
  name: "상태",
  type: "status",
  options: [
    { value: "doing", name: "진행 중" },
    { value: "done", name: "완료" },
  ],
};
const database = { path: "ops.md", id: "ops", fieldsRev: "1" };
const change = {
  evidence: { path: "a.md", database: "ops", revision: "" },
  database,
  view: "work",
  path: "a.md",
  row: null,
  title: "점검",
  field,
  was: "doing",
  value: "done",
};
const known = { ...change, evidence: undefined, row: "new" };
const updated = { path: change.path, row: "new", value: "done", left: null };
const read = (value: string | string[] | null, fields = [field]) => ({
  database: "ops",
  page: { path: "ops.md" },
  definition: { id: "ops", fieldsRev: "2", fields },
  row: { path: change.path, id: "new", cells: { state: { value, issue: null } } },
});
let wire: NotesWire;
const writes = () => wire.requests("notes.row_update");
const changes = () => useRowChanges.getState().changes;
const first = () => Object.values(changes())[0];
const key = () => Object.keys(changes())[0]!;
const refresh = vi.fn(async () => true);
const docs = () => useDocuments.getState();
let off: (() => void) | undefined;
beforeEach(async () => {
  wire = new NotesWire();
  wire.client.start();
  await Promise.resolve();
  change.evidence = {
    database: "ops",
    path: change.path,
    revision: wire.docs.write(noteKey(change.path), "original").hash,
  };
  wire.handlers["notes.row_update"] = () => updated;
  wire.handlers["notes.row"] = () => read("doing");
});
afterEach(() => {
  off?.();
  off = undefined;
  wire.client.stop();
  useRowChanges.setState({ changes: {} });
  refresh.mockClear();
  for (const toast of useToasts.getState().items) useToasts.getState().dismiss(toast.id);
});

test("one press saves the latest typing, writes once and reads the open note before refreshing the list", async () => {
  const note = noteKey(change.path);
  change.evidence.revision = wire.docs.write(note, "old").hash;
  off = docs().connect(wire.client, { journal: memoryJournal(), windowId: "main" });
  docs().open(note, { kind: "note" });
  await docs().settled();
  docs().edit(note, "방금");
  const waiting = pending<void>();
  const task = changeValue(wire.client, change, () => waiting.promise);
  await changeValue(wire.client, change, refresh);
  await vi.waitFor(() => expect(wire.requests("documents.read")).toHaveLength(1));
  expect(
    wire.sent
      .map((m) => m.method)
      .filter((m) => ["documents.save", "notes.row_preview", "notes.row_update", "documents.read"].includes(m)),
  ).toEqual(["documents.save", "notes.row_preview", "notes.row_update", "documents.read"]);
  expect(first()?.state).toBe("sending");
  waiting.resolve();
  await task;
  expect(first()).toBeUndefined();
  expect(refresh).not.toHaveBeenCalled();
});

test("the first ID follows the note into both a queued request and an earlier refusal", async () => {
  const waiting = pending<typeof updated>();
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.busy");
  };
  await changeValue(wire.client, { ...change, field: { ...field, key: "before" } }, refresh);
  wire.handlers["notes.row_update"] = () => waiting.promise;
  const a = changeValue(wire.client, change, refresh);
  const b = changeValue(wire.client, { ...change, field: { ...field, key: "after" } }, refresh);
  await vi.waitFor(() => expect(writes()).toHaveLength(2));
  waiting.resolve(updated);
  await Promise.all([a, b]);
  expect(writes().slice(1)).toEqual(
    [null, "new"].map((row, i) => ({
      database,
      path: change.path,
      row,
      rev: row === null ? expect.any(String) : null,
      view: "work",
      change: { kind: "set", key: i ? "after" : "state", was: "doing", value: "done" },
    })),
  );
  expect(first()).toMatchObject({ state: "refused", row: "new" });
  dropChange(key());
  expect(first()).toBeUndefined();
});

test("a changed value waits for explicit consent, including a null current value", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.state_changed", { what: "value", current: null });
  };
  await changeValue(wire.client, known, refresh);
  expect(first()).toMatchObject({ state: "refused", current: null, value: "done", was: "doing" });
  wire.handlers["notes.row_update"] = () => updated;
  wire.handlers["notes.row"] = () => {
    const same = read(null);
    same.definition.fieldsRev = database.fieldsRev;
    return same;
  };
  await retryChange(wire.client, key(), refresh);
  expect(wire.requests("notes.row")).toEqual([{ at: { by: "id", database: "ops", id: "new" } }]);
  expect(writes()[1]).toMatchObject({ change: { was: null, value: "done" } });
  expect(first()).toBeUndefined();
});

test.each([
  ["notes.open_unsaved", "이 노트를 편집하는 창이 답하지 않았습니다. 그 창에서 저장한 뒤 다시 시도해 주세요."],
  ["notes.busy", "노트 링크를 고치는 중입니다."],
] as const)(
  "a refusal %s keeps the value and retry reads the ID and revision, preserving was",
  async (code, reason) => {
    wire.handlers["notes.row_update"] = () => {
      throw new RpcError(code);
    };
    await changeValue(wire.client, known, refresh);
    expect(first()?.text).toContain(reason);
    expect(first()?.value).toBe("done");
    wire.handlers["notes.row_update"] = () => updated;
    await retryChange(wire.client, key(), refresh);
    expect(wire.requests("notes.row")).toEqual([{ at: { by: "id", database: "ops", id: "new" } }]);
    expect(writes()[1]).toMatchObject({
      database: { ...database, fieldsRev: "2" },
      row: "new",
      change: { was: "doing" },
    });
  },
);

test("a removed choice prevents retry", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.busy");
  };
  await changeValue(wire.client, known, refresh);
  wire.handlers["notes.row"] = () => read("doing", [{ ...field, options: [] }]);
  await retryChange(wire.client, key(), refresh);
  expect(writes()).toHaveLength(1);
  expect(first()?.state).toBe("refused");
});

test.each(["done", "doing"])(
  "a lost reply waits for reconnection, then reads %s without a second write",
  async (value) => {
    wire.handlers["notes.row_update"] = () => {
      wire.close();
    };
    wire.handlers["notes.row"] = () => read(value);
    const pending = changeValue(wire.client, known, refresh);
    await vi.waitFor(() => expect(first()?.state).toBe("checking"));
    expect(wire.requests("notes.row")).toHaveLength(0);
    wire.connect();
    await pending;
    expect(wire.requests("notes.row")).toHaveLength(1);
    expect(writes()).toHaveLength(1);
    if (value === "done") expect(first()).toBeUndefined();
    else expect(first()).toMatchObject({ state: "refused", text: "바꾸지 못했습니다." });
  },
);

test("an unsuccessful check can only check again, and multi ignores order", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("internal");
  };
  wire.handlers["notes.row"] = () => {
    throw new RpcError("internal");
  };
  await changeValue(
    wire.client,
    { ...known, field: { ...field, type: "multi" }, value: ["done", "doing", "done"] },
    refresh,
  );
  expect(first()).toMatchObject({ state: "unsure", text: "저장됐는지 확인하지 못했습니다." });
  wire.handlers["notes.row"] = () => read(["doing", "done"], [{ ...field, type: "multi" }]);
  await retryChange(wire.client, key(), refresh);
  expect(writes()).toHaveLength(1);
  expect(first()).toBeUndefined();
  expect(refresh).toHaveBeenCalledOnce();
});

test("once checks again exactly once on a database notification after scanning", async () => {
  const send = vi.fn(async () => {
    throw new RpcError("internal");
  });
  const check = vi.fn(async () => {
    throw new RpcError("notes.scanning");
  });
  const pending = once(wire.client, send, check);
  await vi.waitFor(() => expect(check).toHaveBeenCalledOnce());
  wire.emit("notes.changed", { rev: "2", paths: [], databases: false });
  expect(check).toHaveBeenCalledOnce();
  wire.emit("notes.changed", { rev: "3", paths: [], databases: true }, "3");
  expect(await pending).toEqual({ unsure: true });
  expect(check).toHaveBeenCalledTimes(2);
  expect(send).toHaveBeenCalledOnce();
});

test("a failed refresh only offers a read, and the reply explains the filter", async () => {
  wire.handlers["notes.row_update"] = () => ({ ...updated, left: { key: "state", op: "is", value: "doing" } });
  const reload = vi.fn(async () => null);
  await changeValue(wire.client, change, reload);
  expect(first()).toBeUndefined();
  const items = useToasts.getState().items;
  expect(items.map((i) => i.title)).toContain(
    "‘점검’을 ‘완료’로 옮겼습니다. 이 보기의 필터(상태: 진행 중)에 맞지 않아 보이지 않습니다.",
  );
  const failed = items.find((i) => i.title === "저장했습니다. 목록을 다시 읽지 못했습니다.");
  expect(failed?.action?.label).toBe("다시 읽기");
  failed?.action?.run();
  expect(reload).toHaveBeenCalledTimes(2);
  expect(writes()).toHaveLength(1);
});

test("a request queued during the refresh also uses the first assigned ID", async () => {
  const waiting = pending<void>();
  const reload = vi.fn(() => waiting.promise);
  const a = changeValue(wire.client, change, reload);
  await vi.waitFor(() => expect(reload).toHaveBeenCalledOnce());
  const b = changeValue(wire.client, { ...change, field: { ...field, key: "second" } }, refresh);
  waiting.resolve();
  await Promise.all([a, b]);
  expect(writes()[1]).toMatchObject({ row: "new" });
});

test("a failure to save the body never holds the row operation longer than two seconds", async () => {
  vi.useFakeTimers();
  try {
    const note = noteKey(change.path);
    change.evidence.revision = wire.docs.write(note, "old").hash;
    off = docs().connect(wire.client, { journal: memoryJournal(), windowId: "main" });
    docs().open(note, { kind: "note" });
    await docs().settled();
    docs().edit(note, "draft");
    wire.docs.failing.set("documents.save", "notes.not_writable");
    const work = changeValue(wire.client, change, refresh);
    await vi.advanceTimersByTimeAsync(1999);
    expect(writes()).toHaveLength(0);
    await vi.advanceTimersByTimeAsync(1);
    await work;
    expect(writes()).toHaveLength(1);
  } finally {
    vi.useRealTimers();
  }
});

test.each(["other", null])("retry never writes to a replacement row with ID %s", async (id) => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.busy");
  };
  await changeValue(wire.client, known, refresh);
  const occupant = read("doing");
  wire.handlers["notes.row"] = () => ({ ...occupant, row: { ...occupant.row, id } });
  await retryChange(wire.client, key(), refresh);
  expect(writes()).toHaveLength(1);
  expect(first()).toMatchObject({ row: "new", value: "done", state: "unsure" });
  expect(first()?.text).toContain("이 노트가 옮겨졌거나");
  await retryChange(wire.client, key(), refresh);
  expect(writes()).toHaveLength(1);
});
test.each(["replacement", "ambiguous", "unassigned", "definition"])(
  "a lost reply cannot confirm %s or hand its ID to the next field",
  async (reason) => {
    const item = reason === "unassigned" ? change : known;
    const occupant = read("done");
    wire.handlers["notes.row"] = () => ({
      ...occupant,
      definition: { ...occupant.definition, id: reason === "definition" ? "other" : "ops" },
      row: {
        ...occupant.row,
        id: reason === "replacement" ? "B" : "new",
        problem: reason === "ambiguous" ? { kind: "same_id", paths: ["a.md", "b.md"] } : null,
      },
    });
    wire.handlers["notes.row_update"] = () => {
      throw new RpcError("internal");
    };
    await Promise.all([
      changeValue(wire.client, item, refresh),
      changeValue(wire.client, { ...item, field: { ...field, key: "other" } }, refresh),
    ]);
    expect(first()).toMatchObject({ state: "unsure", row: item.row, value: "done" });
    if (item.row === null) expect(writes()).toHaveLength(1);
    else
      expect(
        writes()
          .slice(1)
          .every((w) => w.row === item.row),
      ).toBe(true);
    expect(refresh).not.toHaveBeenCalled();
  },
);
test("an assigned ID is never inferred for a refused ID-less edit", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.busy");
  };
  await changeValue(wire.client, change, refresh);
  await retryChange(wire.client, key(), refresh);
  expect(writes()).toHaveLength(1);
  expect(first()).toMatchObject({ state: "unsure", row: null });
});
test("the filter notice distinguishes a date before the deadline", async () => {
  wire.handlers["notes.row_update"] = () => ({ ...updated, left: { key: "due", op: "before", value: "2026-12-30" } });
  await changeValue(wire.client, known, refresh);
  expect(useToasts.getState().items.at(-1)?.title).toContain("2026-12-30 이전");
});

test.each(["busy", "override", "changed body", "missing revision"])(
  "ID-less retry verifies the refused file for %s",
  async (scenario) => {
    const note = noteKey(change.path);
    const current = scenario === "override" ? null : "doing";
    const document = "---\ndevbox-row: ops\n" + (current ? "state: doing\n" : "") + "---\n원본";
    if (scenario !== "missing revision") change.evidence.revision = wire.docs.write(note, document).hash;
    else wire.docs.files.clear();
    const unassigned = read(current);
    if (scenario === "override") unassigned.definition.fieldsRev = database.fieldsRev;
    wire.handlers["notes.row"] = () => ({
      ...unassigned,
      row: { ...unassigned.row, id: null, rev: revOf(document).hash },
    });
    wire.handlers["notes.row_update"] = () => {
      throw scenario === "override"
        ? new RpcError("notes.state_changed", { what: "value", current: null })
        : new RpcError("notes.busy");
    };
    await changeValue(wire.client, change, refresh);
    const refused = key();
    expect(first()).toMatchObject({ state: scenario === "missing revision" ? "unsure" : "refused", row: null });
    wire.docs.write(note, scenario === "changed body" ? document + " 수정" : document);
    wire.handlers["notes.row_update"] = () => updated;
    await retryChange(wire.client, refused, refresh);
    if (scenario === "changed body" || scenario === "missing revision") {
      expect(writes()).toHaveLength(scenario === "missing revision" ? 0 : 1);
      expect(first()).toMatchObject({ row: null, state: "unsure", value: "done" });
    } else {
      expect(writes()).toHaveLength(2);
      expect(writes()[1]).toMatchObject({ row: null, change: { was: current, value: "done" } });
      expect(first()).toBeUndefined();
    }
  },
);

test("retrying a corrected value never targets an identified replacement", async () => {
  keepInvalid(known, "bad");
  const other = read("doing");
  wire.handlers["notes.row"] = () => ({ ...other, row: { ...other.row, id: "other" } });
  await repairChange(wire.client, key(), "done", refresh);
  expect(writes()).toHaveLength(0);
  expect(first()).toMatchObject({ needsRead: true, row: "new", value: "done" });
});

test("the last read before an ID-less retry catches replacement during row lookup", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.busy");
  };
  await changeValue(wire.client, change, refresh);
  wire.handlers["notes.row"] = () => {
    wire.docs.write(noteKey(change.path), "replacement");
    const prior = read("doing");
    return { ...prior, row: { ...prior.row, id: null } };
  };
  await retryChange(wire.client, key(), refresh);
  expect(writes()).toHaveLength(1);
  expect(first()).toMatchObject({ value: "done", needsRead: true });
});

test("rereading an unverified ID-less draft never saves the current body", async () => {
  const note = noteKey(change.path);
  off = docs().connect(wire.client, { journal: memoryJournal(), windowId: "main" });
  docs().open(note, { kind: "note" });
  await docs().settled();
  docs().edit(note, "unsaved");
  useRowChanges.setState({ changes: { draft: { ...change, state: "unsure", needsRead: true } } });
  await retryChange(wire.client, "draft", refresh);
  expect(wire.requests("documents.save")).toHaveLength(0);
  expect(writes()).toHaveLength(0);
});

test.each(["invalid", "refused"])("an identified %s draft follows the verified ID after rename", async (kind) => {
  const moved = { ...updated, path: "moved.md" };
  const occupant = read("doing");
  wire.handlers["notes.row"] = ({ at }) =>
    (at as { by: string }).by === "id"
      ? { ...occupant, row: { ...occupant.row, path: moved.path } }
      : { ...occupant, row: { ...occupant.row, id: "replacement" } };
  if (kind === "invalid") keepInvalid(known, "bad");
  else {
    wire.handlers["notes.row_update"] = () => {
      throw new RpcError("notes.busy");
    };
    await changeValue(wire.client, known, refresh);
  }
  wire.handlers["notes.row_update"] = () => moved;
  if (kind === "invalid") await repairChange(wire.client, key(), "done", refresh);
  else await retryChange(wire.client, key(), refresh);
  expect(writes().at(-1)).toMatchObject({ path: moved.path, row: "new", change: { was: "doing", value: "done" } });
  expect(first()).toBeUndefined();
});
test("an absent first write on an unchanged anonymous row permits explicit retry", async () => {
  const file = noteKey(change.path);
  const rev = wire.docs.write(file, "same");
  const record = read("doing");
  wire.handlers["notes.row"] = () => ({ ...record, row: { ...record.row, id: null, rev: rev.hash } });
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("internal");
  };
  await changeValue(
    wire.client,
    { ...change, evidence: { database: "ops", path: change.path, revision: rev.hash } },
    refresh,
  );
  expect(first()?.state).toBe("refused");
  expect(writes()).toHaveLength(1);
  wire.handlers["notes.row_update"] = () => updated;
  await retryChange(wire.client, key(), refresh);
  expect(writes()).toHaveLength(2);
  expect(first()).toBeUndefined();
});

test("a missing gesture proof cannot be replaced by the occupant on disk", async () => {
  await changeValue(wire.client, { ...change, evidence: undefined }, refresh);
  expect(writes()).toHaveLength(0);
  expect(first()).toMatchObject({ state: "unsure", value: "done" });
});
