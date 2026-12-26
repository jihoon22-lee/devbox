import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { Cell, Field, Row } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { createQuitPreparation } from "../../../shell/quitPreparation";
import { useDocuments } from "../../documents/store";
import { noteCloseHandler } from "../closeNoteWindow";
import { NotesWire } from "../test-wire";
import { DatabaseBlock } from "./DatabaseBlock";
import { useRowChanges } from "./rowChanges";

const rows: Row[] = Array.from({ length: 1000 }, (_, i) => ({
  id: String(i),
  title: "행 " + i,
  path: i + ".md",
  rev: null,
  cells: { url: { value: "https://example.com", issue: null } },
  problem: null,
}));
const open = vi.fn();
beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(600);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  open.mockClear();
  useRowChanges.setState({ changes: {}, confirmed: {}, blocked: undefined });
});
const key = (key: string, ctrlKey = false) => fireEvent.keyDown(document.activeElement!, { key, ctrlKey });
function selected(index: number, col: number) {
  const cell = screen.getByRole("grid").querySelector('[aria-selected="true"]')!;
  expect(cell).toHaveFocus();
  expect(cell.parentElement).toHaveAttribute("aria-rowindex", String(index + 2));
  expect(cell).toHaveAttribute("aria-colindex", String(col + 1));
}
function enter() {
  const first = screen.getByRole("grid").querySelector<HTMLElement>('[tabindex="0"]')!;
  act(() => first.focus());
}
async function editable(type: Field["type"] = "text", problem: Row["problem"] = null, cell?: Cell, anonymous = false) {
  const wire = new NotesWire();
  const field: Field = {
    key: "data",
    name: "값",
    type,
    options: ["multi", "status", "select"].includes(type)
      ? [
          { name: "완료", value: "done" },
          { name: "할 일", value: "todo" },
        ]
      : undefined,
  };
  let a = {
    ...rows[0]!,
    id: anonymous ? null : "0",
    problem,
    cells: { data: cell ?? { value: type === "number" ? "12" : type === "checkbox" ? "false" : "원래", issue: null } },
  };
  const b = { ...rows[1]!, cells: type === "checkbox" && !cell ? a.cells : {} };
  const shown = anonymous ? [field, { ...field, key: "other", name: "다른 값" }] : [field];
  if (anonymous) a.rev = wire.docs.write({ root: "vault", path: a.path }, "A").hash;
  wire.handlers["notes.row"] = () => ({
    database: "ops",
    row: a,
    page: { path: "ops.md" },
    definition: { id: "ops", fieldsRev: "one", fields: shown },
  });
  let items: Row[] = [a, b];
  wire.handlers["notes.database_view"] = () => ({
    id: "ops",
    path: "ops.md",
    view: "all",
    definition: {
      id: "ops",
      fieldsRev: "one",
      fields: shown,
      views: [{ type: "table", id: "all", name: "전체", columns: shown.map((f) => f.key), filters: [] }],
    },
    groups: [{ option: null, count: items.length, rows: items, nextCursor: null }],
    count: items.length,
    total: items.length,
  });
  wire.handlers["notes.row_update"] = () => ({ path: a.path, row: "0", value: "완료", left: null });
  const ui = render(
    <RpcProvider client={wire.client}>
      <DatabaseBlock path="ops.md" text={() => ""} onOpen={open} onSource={vi.fn()} />
    </RpcProvider>,
  );
  await screen.findByRole("grid");
  enter();
  key("ArrowRight");
  return {
    wire,
    ui,
    writes: () => wire.requests("notes.row_update"),
    async refresh(remove: boolean, replacement?: string) {
      if (replacement) a = { ...a, rev: replacement };
      items = replacement ? [a, b] : remove ? [b] : [b, a];
      const count = wire.requests("notes.database_view").length;
      await act(async () => wire.emit("notes.changed", { rev: "2", databases: true, paths: [] }));
      await waitFor(() => expect(wire.requests("notes.database_view").length).toBeGreaterThan(count));
      await waitFor(() =>
        expect(screen.getByRole("grid").closest("[aria-busy]")).toHaveAttribute("aria-busy", "false"),
      );
    },
  };
}
test.each([false, true])("a focused cell survives a refresh until commit, removal %s", async (remove) => {
  const { refresh, writes } = await editable();
  key("F2");
  const input = screen.getByRole("textbox");
  fireEvent.compositionStart(input);
  fireEvent.change(input, { target: { value: "완료" } });
  await refresh(remove);
  expect(screen.getByRole("textbox")).toBe(input);
  expect(input).toHaveFocus();
  expect(writes()).toHaveLength(0);
  fireEvent.compositionEnd(input);
  key("Enter");
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(writes()[0]).toMatchObject({ path: "0.md", change: { key: "data", was: "원래", value: "완료" } });
  await waitFor(() => selected(remove ? 0 : 1, 1));
});
test("leaving an invalid number keeps the exact draft for repair", async () => {
  const { writes } = await editable("number");
  key("Enter");
  const input = screen.getByRole("textbox");
  fireEvent.change(input, { target: { value: "12a" } });
  fireEvent.blur(input);
  expect(screen.getByText("‘12a’는 숫자가 아니라서 저장하지 않았습니다.")).toBeVisible();
  expect(writes()).toHaveLength(0);
  fireEvent.click(screen.getByText("다시 고치기"));
  expect(screen.getByRole("textbox")).toHaveValue("12a");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "17" } });
  key("Enter");
  await waitFor(() => expect(writes()[0]).toMatchObject({ change: { was: "12", value: "17" } }));
  expect(screen.queryByText("버리기")).toBeNull();
});
test.each(["13", "12a"])("detaching an editor with %s keeps exactly one outcome", async (value) => {
  const { ui, wire, writes } = await editable("number");
  key("Enter");
  fireEvent.change(screen.getByRole("textbox"), { target: { value } });
  // Closing a note removes the editor while the window still owns the connection.
  await act(async () => ui.rerender(<RpcProvider client={wire.client}>{null}</RpcProvider>));
  expect(writes()).toHaveLength(value === "13" ? 1 : 0);
  expect(Object.keys(useRowChanges.getState().changes)).toHaveLength(value === "13" ? 0 : 1);
});
test("no-op and cancellation never send, Backspace clears once", async () => {
  const { writes } = await editable();
  key("Enter");
  key("Enter");
  key("Enter");
  key("Escape");
  key("Backspace");
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(writes()[0]).toMatchObject({ change: { was: "원래", value: null } });
});
test("space toggles a checkbox", async () => {
  const { writes } = await editable("checkbox");
  key(" ");
  await waitFor(() => expect(writes()[0]).toMatchObject({ change: { was: "false", value: "true" } }));
});
test("a duplicate ID needs confirmation and a refusal only offers an explicit retry", async () => {
  const { wire, writes } = await editable("text", { kind: "same_id", paths: ["0.md", "1.md"] });
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.busy");
  };
  key("Enter");
  fireEvent.click(screen.getByRole("button", { name: "새 행으로 만들기" }));
  expect(screen.getByText("이 노트에 새 행 ID를 붙입니다. 다른 노트는 그대로입니다.")).toBeVisible();
  expect(writes()).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "새 행으로 만들기" }));
  await screen.findByText(/노트 링크를 고치는 중입니다/);
  expect(writes()).toHaveLength(1);
  expect(writes()[0]).toMatchObject({ path: "0.md", row: "0", change: { kind: "new_id" } });
  fireEvent.click(screen.getByText("그대로 두기"));
  expect(writes()).toHaveLength(1);
});

test("a suggested multi repair only replaces its matching unknown item", async () => {
  const { writes } = await editable("multi", null, {
    value: ["todo", "완료", "other"],
    issue: { kind: "unknown", items: ["완료", "other"], suggest: "done" },
  });
  key("Enter");
  fireEvent.click(screen.getByRole("button", { name: "‘완료’으로 고치기" }));
  await waitFor(() =>
    expect(writes()[0]).toMatchObject({ change: { was: ["todo", "완료", "other"], value: ["todo", "done", "other"] } }),
  );
});
test.each(["? devbox-row", "!!str data: 5", "&key data: 5", "*key : 5", "<<: *defaults"])(
  "an uncertain declaration %s opens the flagged line and stays read-only",
  async (declaration) => {
    const { wire, writes } = await editable("text", { kind: "uncertain", line: 4 });
    const before = "---\ndevbox-row: ops/0\ndata: text\n";
    const { usePlaces, forgetPlace } = await import("../notePlace");
    forgetPlace("0.md");
    wire.docs.write({ root: "vault", path: "0.md" }, before + declaration + "\n---\n");
    key("Enter");
    expect(screen.queryByText("다른 값으로 고치기")).toBeNull();
    expect(screen.queryByText("새 행으로 만들기")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "원문에서 열기" }));
    await waitFor(() => expect(open).toHaveBeenCalledWith("0.md"));
    expect(usePlaces.getState().places["0.md"]).toEqual({ at: before.length });
    expect(writes()).toHaveLength(0);
  },
);
test("a stale declaration line does not jump to an unrelated property", async () => {
  const { wire } = await editable("text", { kind: "uncertain", line: 3 });
  wire.docs.write({ root: "vault", path: "0.md" }, "---\ndevbox-row: ops/0\nother: text\n---\n");
  key("Enter");
  fireEvent.click(screen.getByRole("button", { name: "원문에서 열기" }));
  await waitFor(() => expect(open).toHaveBeenCalledWith("0.md"));
  const { usePlaces } = await import("../notePlace");
  expect(usePlaces.getState().places["0.md"]).toBeUndefined();
});
test("unread cells show their raw value and only open the corresponding line in source", async () => {
  const { wire, writes } = await editable("text", null, {
    value: null,
    issue: { kind: "unread", raw: "<img>\u202E", line: 3 },
  });
  wire.docs.write({ root: "vault", path: "0.md" }, "---\ntitle: A\ndata: {}\n---\n");
  key("Enter");
  expect(screen.getByText("<img>\\u202E")).toBeVisible();
  expect(screen.queryByText("다른 값으로 고치기")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "원문에서 열기" }));
  await waitFor(() => expect(open).toHaveBeenCalledWith("0.md"));
  const { usePlaces } = await import("../notePlace");
  const { useNoteViews } = await import("../noteViews");
  expect(useNoteViews.getState().modes["0.md"]).toBe("source");
  expect(usePlaces.getState().places["0.md"]).toEqual({ at: "---\ntitle: A\n".length });
  expect(writes()).toHaveLength(0);
});
test("an empty replacement left untouched does not clear the bad value", async () => {
  const { writes } = await editable("number", null, { value: "12a", issue: { kind: "invalid" } });
  key("Enter");
  fireEvent.click(screen.getByRole("button", { name: "다른 값으로 고치기" }));
  const input = await screen.findByRole("textbox");
  expect(input).toHaveValue("");
  await act(async () => {
    fireEvent.blur(input);
  });
  expect(writes()).toHaveLength(0);
});

test("a disconnected edit stays visible for an explicit retry", async () => {
  const { wire, writes } = await editable();
  key("Enter");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "오프라인" } });
  act(() => wire.close());
  key("Enter");
  expect(writes()).toHaveLength(0);
  expect(screen.getByText(/오프라인/)).toBeVisible();
  expect(screen.getByText("다시 시도")).toHaveAttribute("aria-disabled", "true");
});
test("a checkbox stays focused and shows its pending value without another request", async () => {
  const { wire, writes } = await editable("checkbox");
  let resolve!: () => void;
  wire.handlers["notes.row_update"] = () =>
    new Promise((done) => {
      resolve = () => done({ path: "0.md", row: "0", value: "true", left: null });
    });
  const cell = document.activeElement;
  fireEvent.click(screen.getAllByRole("checkbox")[0]!);
  await screen.findByText("저장하는 중");
  expect(cell).toHaveFocus();
  expect(cell).toHaveAttribute("aria-disabled", "true");
  expect(screen.getAllByRole("checkbox")[0]).toHaveAttribute("aria-checked", "true");
  key(" ");
  await waitFor(() => expect(writes()).toHaveLength(1));
  await act(async () => resolve());
  await waitFor(() => expect(screen.queryByText("저장하는 중")).toBeNull());
  expect(writes()).toHaveLength(1);
});

test("a malformed checkbox waits for an explicit replacement", async () => {
  const { writes } = await editable("checkbox", null, { value: "perhaps", issue: { kind: "invalid" } });
  key("Enter");
  fireEvent.click(screen.getByRole("button", { name: "다른 값으로 고치기" }));
  expect(writes()).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "체크 해제" }));
  await waitFor(() => expect(writes()[0]).toMatchObject({ change: { was: "perhaps", value: "false" } }));
});

const typeInCell = (value: string) => fireEvent.change(screen.getByRole("textbox"), { target: { value } });
test.each([false, true])(
  "the invalid line cannot follow a replacement at the old path, ID assigned %s",
  async (assigned) => {
    const { wire, writes, refresh } = await editable("number", null, undefined, true);
    key("Enter");
    typeInCell("12a");
    fireEvent.blur(screen.getByRole("textbox"));
    const context = screen.queryByText(/행 0 · 값/);
    const replacement = wire.docs.write({ root: "vault", path: "0.md" }, "B");
    if (assigned) {
      // The second gesture must see the new occupant. The invalid first draft still belongs to A.
      await refresh(false, replacement.hash);
      key("ArrowRight");
      key("Enter");
      typeInCell("19");
      key("Enter");
      await waitFor(() =>
        expect(writes()[0]).toMatchObject({ rev: replacement.hash, change: { key: "other", value: "19" } }),
      );
      await waitFor(() => expect(screen.queryByText("저장하는 중")).toBeNull());
    }
    fireEvent.click(screen.getByText("다시 고치기"));
    typeInCell("17");
    await act(async () => key("Enter"));
    expect(writes()).toHaveLength(assigned ? 1 : 0);
    expect(context).not.toBeNull();
    await act(async () => fireEvent.click(screen.getByText("다시 읽기")));
    expect(writes()).toHaveLength(assigned ? 1 : 0);
    expect(screen.getByText(/17/)).toBeVisible();
    expect(screen.getByText("다시 읽기")).toBeVisible();
  },
);
test.each([false, true])(
  "offline ID-less edits can retry only the original revision, replaced %s",
  async (replaced) => {
    const { wire, writes } = await editable("number", null, undefined, true);
    key("Enter");
    typeInCell("17");
    await act(async () => {});
    act(() => wire.close());
    key("Enter");
    if (replaced) wire.docs.write({ root: "vault", path: "0.md" }, "B");
    await act(async () => wire.connect());
    await act(async () => fireEvent.click(screen.getByText("다시 시도")));
    expect(writes()).toHaveLength(replaced ? 0 : 1);
    if (replaced) expect(screen.getByText("다시 읽기")).toBeVisible();
    else expect(writes()[0]).toMatchObject({ row: null, change: { was: "12", value: "17" } });
  },
);
test("a still-open second input receives the first ID only for its original revision", async () => {
  const { wire, writes } = await editable("number", null, undefined, true);
  let release!: () => void;
  wire.handlers["notes.row_update"] = () =>
    new Promise((done) => {
      release = () => done({ path: "0.md", row: "first", value: "13", left: null });
    });
  key("Enter");
  typeInCell("13");
  key("Tab");
  await waitFor(() => expect(writes()).toHaveLength(1));
  key("Enter");
  typeInCell("14");
  await act(async () => release());
  wire.handlers["notes.row_update"] = () => ({ path: "0.md", row: "first", value: "14", left: null });
  await act(async () => key("Enter"));
  expect(writes().map((w) => w.row)).toEqual([null, "first"]);
});
test.each(["Enter", "Tab", "undo"])("opening escaped line breaks and %s never normalizes the note", async (how) => {
  const { writes } = await editable("text", null, { issue: null, value: "a\r\nb\rc" });
  key("Enter");
  if (how === "undo") {
    typeInCell("x");
    typeInCell("a\nb\nc");
  }
  await act(async () => key(how === "undo" ? "Enter" : how));
  expect(writes()).toHaveLength(0);
  selected(0, 1);
});
test.each(["15", null])("a conflict immediately shows %s without a notification", async (current) => {
  const { wire, writes, refresh } = await editable("number");
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.state_changed", { what: "value", current });
  };
  key("Enter");
  typeInCell("17");
  await act(async () => key("Enter"));
  const cell = () => screen.getAllByRole("gridcell")[1]!;
  expect(cell()).not.toHaveTextContent("12");
  if (current) expect(cell()).toHaveTextContent(current);
  expect(writes()).toHaveLength(1);
  expect(screen.getByText("‘17’으로 바꾸기")).toBeVisible();
  await refresh(false);
  expect(screen.getAllByRole("gridcell")[3]).toHaveTextContent("12");
  expect(writes()).toHaveLength(1);
});
test.each(["close", "quit"])("%s finishes composition and waits for a delayed row write", async (how) => {
  const { wire, writes } = await editable();
  let release!: () => void;
  wire.handlers["notes.row_update"] = () =>
    new Promise((done) => {
      release = () => done({ path: "0.md", row: "0", value: "완료", left: null });
    });
  key("Enter");
  const input = screen.getByRole("textbox");
  fireEvent.compositionStart(input);
  typeInCell("완료");
  const done = vi.fn(async () => {});
  const blocked = vi.fn();
  const docs = useDocuments.getState();
  const close = noteCloseHandler(done, blocked);
  const quit = createQuitPreparation(docs, done, blocked);
  try {
    let request!: Promise<void>;
    await act(async () => {
      request = how === "close" ? close({ preventDefault: vi.fn() }) : quit.prepare(1);
    });
    expect(done).not.toHaveBeenCalled();
    expect(writes()).toHaveLength(1);
    expect(writes()[0]?.change).toMatchObject({ value: "완료" });
    await act(async () => {
      release();
      await request;
    });
    expect(done).toHaveBeenCalledOnce();
    expect(blocked).not.toHaveBeenCalled();
  } finally {
    act(() => quit.dispose());
    useDocuments.setState({ windowClosing: false });
  }
});
test.each(["invalid", "refused"])("a native close keeps a %s draft", async (reason) => {
  const { wire, writes } = await editable("number");
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.busy");
  };
  key("Enter");
  typeInCell(reason === "invalid" ? "12a" : "17");
  const destroy = vi.fn(async () => {}),
    blocked = vi.fn();
  try {
    await act(async () => noteCloseHandler(destroy, blocked)({ preventDefault: vi.fn() }));
    expect(destroy).not.toHaveBeenCalled();
    expect(blocked).toHaveBeenCalledOnce();
    expect(writes()).toHaveLength(reason === "invalid" ? 0 : 1);
    expect(screen.getByText(reason === "invalid" ? /12a/ : /노트 링크/)).toBeVisible();
  } finally {
    useDocuments.setState({ windowClosing: false });
  }
});
test.each(["text", "url", "date", "number", "checkbox", "multi", "status", "select"] as const)(
  "Delete clears %s once and leaves focus in the grid",
  async (kind) => {
    const value =
      kind === "multi"
        ? ["done"]
        : kind === "date"
          ? "2026-12-30"
          : kind === "checkbox"
            ? "true"
            : kind === "number"
              ? "12"
              : "done";
    const { writes } = await editable(kind, null, { issue: null, value });
    if (kind !== "checkbox") {
      key("Enter");
      key("Escape");
      selected(0, 1);
      key("Enter");
      fireEvent.keyDown(document.activeElement!, { key: "Tab", shiftKey: true });
      selected(0, 0);
      key("ArrowRight");
      expect(writes()).toHaveLength(0);
    }
    await act(async () => key("Delete"));
    expect(writes()).toHaveLength(1);
    expect(writes()[0]?.change).toMatchObject({ was: value, value: null });
    selected(0, 1);
  },
);

test("a key in the body is never used as the front matter location", async () => {
  const { wire } = await editable("number", null, { value: "bad", issue: { kind: "invalid" } });
  wire.docs.write({ root: "vault", path: "0.md" }, "---\nother: A\n---\ndata: in the body");
  key("Enter");
  fireEvent.click(screen.getByText("원문에서 열기"));
  await waitFor(() => expect(open).toHaveBeenCalledWith("0.md"));
  const { usePlaces } = await import("../notePlace");
  expect(usePlaces.getState().places["0.md"]).toBeUndefined();
  const { useToasts } = await import("../../../ui");
  expect(useToasts.getState().items.at(-1)?.title).toContain("줄을 찾지 못했습니다");
});

test.each(["Delete", "Backspace", " ", "Enter"])("a held %s cannot change the next row", async (press) => {
  const { writes, refresh } = await editable("checkbox");
  await act(async () => key(press));
  await refresh(true);
  selected(0, 1);
  await act(async () => {
    expect(fireEvent.keyDown(document.activeElement!, { key: press, repeat: true })).toBe(false);
  });
  expect(writes()).toHaveLength(1);
  fireEvent.keyUp(document.activeElement!, { key: press });
  await act(async () => key(press));
  expect(writes()).toHaveLength(2);
});
test.each(["Tab", "Enter"])("untouched multi repair in grid ignores %s", async (press) => {
  const { writes } = await editable("multi", null, {
    value: ["todo", "legacy"],
    issue: { kind: "unknown", items: ["legacy"], suggest: null },
  });
  key("Enter");
  fireEvent.click(screen.getByRole("button", { name: "다른 값으로 고치기" }));
  await act(async () => key(press));
  expect(writes()).toHaveLength(0);
});

test.each(["Delete", " "])("immediate anonymous %s keeps the originally displayed revision", async (press) => {
  const { wire, writes } = await editable("checkbox", null, undefined, true);
  wire.docs.write({ root: "vault", path: "0.md" }, "B");
  await act(async () => key(press));
  expect(writes()).toHaveLength(0);
  expect(Object.values(useRowChanges.getState().changes)[0]).toMatchObject({ state: "unsure" });
});
