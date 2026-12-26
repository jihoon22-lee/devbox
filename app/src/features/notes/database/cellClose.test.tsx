import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { createQuitPreparation } from "../../../shell/quitPreparation";
import { useDocuments } from "../../documents/store";
import { noteCloseHandler } from "../closeNoteWindow";
import { NotesWire } from "../test-wire";
import { CellCloseDialog } from "./CellCloseDialog";
import { DatabaseBlock } from "./DatabaseBlock";
import { useRowChanges } from "./rowChanges";

let wire: NotesWire;
let fresh = false;
const writes = () => wire.requests("notes.row_update");
const row = (id: number) => ({
  id: String(id),
  title: "행 " + id,
  path: id + ".md",
  problem: null,
  rev: null,
  cells: { data: { value: fresh ? "20" : "12", issue: null } },
});
const key = (key: string, ctrlKey = false) => fireEvent.keyDown(document.activeElement!, { key, ctrlKey });
const cell = () => screen.getAllByRole("gridcell")[1]!;
async function show(type = "number", pages = false, twoGrids = false) {
  wire = new NotesWire();
  fresh = false;
  wire.handlers["notes.database_view"] = ({ cursor }) => ({
    id: "ops",
    rev: "1",
    path: "ops.md",
    view: "all",
    definition: {
      id: "ops",
      fieldsRev: "one",
      fields: [{ key: "data", type, name: "값" }],
      views: [{ type: "table", id: "all", name: "전체", columns: ["data"], filters: [] }],
    },
    groups: [
      {
        option: null,
        count: pages ? 81 : 1,
        rows: cursor ? [row(80)] : Array.from({ length: pages ? 80 : 1 }, (_, i) => row(i)),
        nextCursor: pages && !cursor ? "more" : null,
      },
    ],
    total: pages ? 81 : 1,
    count: pages ? 81 : 1,
  });
  const ui = render(
    <RpcProvider client={wire.client}>
      <DatabaseBlock path="ops.md" text={() => ""} onOpen={vi.fn()} onSource={vi.fn()} />
      {twoGrids && <DatabaseBlock path="ops.md" text={() => ""} onOpen={vi.fn()} onSource={vi.fn()} />}
    </RpcProvider>,
  );
  await waitFor(() => expect(screen.getAllByRole("grid")).toHaveLength(twoGrids ? 2 : 1));
  act(() => cell().focus());
  return ui;
}
beforeEach(() => {
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(600);
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  useRowChanges.setState({ changes: {}, blocked: undefined, confirmed: {} });
});
test.each(["close", "quit"])(
  "%s freezes cell starts through a slow document preparation, then rolls back",
  async (mode) => {
    await show();
    let finish!: (safe: boolean) => void;
    const prepare = vi.spyOn(useDocuments.getState(), "prepareWindowClose").mockImplementation(
      () =>
        new Promise((resolve) => {
          finish = resolve;
        }),
    );
    const done = vi.fn(async () => {}),
      blocked = vi.fn();
    const quit = createQuitPreparation(useDocuments.getState(), done, blocked);
    const close = noteCloseHandler(done, blocked);
    let request!: Promise<void>;
    await act(async () => {
      request = mode === "quit" ? quit.prepare(1) : close({ preventDefault: vi.fn() });
    });
    expect(prepare).toHaveBeenCalled();
    try {
      key("Enter");
      key("Delete");
      expect(screen.queryByRole("textbox")).toBeNull();
      expect(cell()).toHaveAttribute("aria-disabled", "true");
      expect(writes()).toHaveLength(0);
    } finally {
      await act(async () => {
        finish(false);
        await request;
        quit.dispose();
      });
    }
    key("Enter");
    expect(screen.getByRole("textbox")).toHaveFocus();
  },
);
test("a disconnect during a delayed save ends the close and keeps the draft", async () => {
  await show();
  wire.handlers["notes.row_update"] = () => new Promise(() => {});
  key("Enter");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "17" } });
  const destroy = vi.fn(async () => {}),
    blocked = vi.fn();
  let closing!: Promise<void>;
  await act(async () => {
    closing = noteCloseHandler(destroy, blocked)({ preventDefault: vi.fn() });
  });
  expect(writes()).toHaveLength(1);
  try {
    await act(async () => wire.close());
    expect(blocked).toHaveBeenCalledOnce();
    expect(useRowChanges.getState().blocked?.disconnected).toBe(true);
    expect(destroy).not.toHaveBeenCalled();
    expect(screen.getByText(/17/)).toBeVisible();
  } finally {
    wire.handlers["notes.row"] = () => {
      throw new RpcError("notes.busy");
    };
    await act(async () => {
      wire.connect();
      await closing;
    });
  }
  expect(writes()).toHaveLength(1);
});
test("an orphaned draft can be discarded from the blocked quit itself", async () => {
  const ui = await show();
  key("Enter");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "12a" } });
  fireEvent.blur(screen.getByRole("textbox"));
  ui.unmount();
  const docs = { prepareWindowClose: vi.fn(async () => true), cancelWindowClose: vi.fn() };
  const ack = vi.fn(async () => {});
  const quit = createQuitPreparation(docs, ack, vi.fn());
  try {
    await quit.prepare(1);
    expect(ack).toHaveBeenCalledWith(1, false);
    quit.cancel(1);
    render(<CellCloseDialog />);
    expect(screen.getByRole("dialog")).toHaveTextContent("0.md");
    expect(screen.getByRole("dialog")).toHaveTextContent("12a");
    fireEvent.click(screen.getByText("버리기"));
    await act(async () => quit.prepare(2));
    expect(ack).toHaveBeenCalledWith(2, true);
  } finally {
    act(() => quit.dispose());
  }
});
test.each(["15", null])("confirmed %s survives dismissal and appending another page", async (current) => {
  await show("number", true);
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.state_changed", { what: "value", current });
  };
  key("Enter");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "17" } });
  await act(async () => key("Enter"));
  fireEvent.click(screen.getByText("그대로 두기"));
  expect(cell()).not.toHaveTextContent("12");
  if (current) expect(cell()).toHaveTextContent(current);
  act(() => cell().focus());
  const grid = screen.getByRole("grid");
  fireEvent.scroll(grid, { target: { scrollTop: 2300 } });
  await waitFor(() => expect(wire.requests("notes.database_view").some((r) => r.cursor === "more")).toBe(true));
  await waitFor(() => expect(grid.closest("[aria-busy]")).toHaveAttribute("aria-busy", "false"));
  fireEvent.scroll(grid, { target: { scrollTop: 0 } });
  await waitFor(() => expect(screen.getByText("행 0")).toBeVisible());
  expect(cell()).not.toHaveTextContent("12");
  fresh = true;
  act(() => wire.emit("notes.changed", { rev: "2", databases: true, paths: [] }));
  await waitFor(() => expect(cell()).toHaveTextContent("20"));
  expect(writes()).toHaveLength(1);
});
test("a partial date can be repaired with the exact typed segments after blur", async () => {
  await show("date");
  key("Enter");
  const input = screen.getByLabelText("행 0 · 값");
  expect(input).toHaveAttribute("placeholder", "2026-12-24");
  fireEvent.change(input, { target: { value: "2028-02-" } });
  fireEvent.blur(input);
  fireEvent.click(screen.getByText("다시 고치기"));
  expect(screen.getByRole("textbox")).toHaveValue("2028-02-");
  expect(writes()).toHaveLength(0);
});

test.each(["15", null])("another grid refreshing cannot replace the open editor's was (%s)", async (current) => {
  await show("number", false, true);
  let disk: string | null = current;
  wire.handlers["notes.row_update"] = ({ change }) => {
    const { was, value } = change as { was: string | null; value: string };
    if (was !== disk) throw new RpcError("notes.state_changed", { what: "value", current: disk });
    disk = value;
    return { path: "0.md", row: "0", value, left: null };
  };
  key("Enter");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "16" } });
  await act(async () => key("Enter"));
  expect(writes()).toHaveLength(1);
  fireEvent.click(screen.getAllByText("그대로 두기")[0]!);
  act(() => cell().focus());
  key("Enter");
  const input = screen.getByRole("textbox");
  expect(input).toHaveValue(current ?? "");
  fireEvent.change(input, { target: { value: "17" } });
  disk = "12";
  act(() => wire.emit("notes.changed", { rev: "2", databases: true, paths: [] }));
  await waitFor(() => expect(Object.keys(useRowChanges.getState().confirmed)).toHaveLength(0));
  expect(input).toHaveFocus();
  expect(input).toHaveValue("17");
  await act(async () => key("Enter"));
  expect(writes().slice(1)).toEqual([
    expect.objectContaining({ change: { kind: "set", key: "data", was: current, value: "17" } }),
  ]);
  expect(disk).toBe("12");
  expect(Object.values(useRowChanges.getState().changes)).toMatchObject([
    { state: "refused", value: "17", current: "12" },
  ]);
});

test.each(["close", "quit"])("a database dialog blocks native %s with a draft or pending submit", async (mode) => {
  await show();
  let reply!: () => void;
  wire.handlers["notes.row_create"] = () =>
    new Promise((_, reject) => {
      reply = () => reject(new RpcError("notes.scanning"));
    });
  fireEvent.click(screen.getByRole("button", { name: "새 행" }));
  const title = await screen.findByRole("textbox", { name: "제목" });
  fireEvent.change(title, { target: { value: "계획" } });
  const done = vi.fn(async () => {}),
    blocked = vi.fn();
  const docs = useDocuments.getState();
  const quit = createQuitPreparation(docs, done, blocked);
  const attempt = (n: number) =>
    act(async () => {
      if (mode === "quit") {
        await quit.prepare(n);
        if (n < 4) quit.cancel(n);
      } else await noteCloseHandler(done, blocked)({ preventDefault: vi.fn() });
    });
  try {
    await attempt(1);
    expect.soft(blocked).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "만들기" }));
    await waitFor(() => expect(reply).toBeDefined());
    await attempt(2);
    expect.soft(blocked).toHaveBeenCalledTimes(2);
    await act(async () => reply());
    await attempt(3);
    expect(blocked).toHaveBeenCalledTimes(3);
    expect(title).toHaveValue("계획");
    fireEvent.click(screen.getByRole("button", { name: "취소" }));
    await attempt(4);
    if (mode === "quit") expect(done).toHaveBeenLastCalledWith(4, true);
    else expect(done).toHaveBeenCalledOnce();
  } finally {
    act(() => quit.dispose());
    useDocuments.setState({ windowClosing: false });
  }
});
test("same labels distinguish each notice and name the field and file", async () => {
  await show();
  const draft = {
    title: "제목",
    row: "a",
    path: "a.md",
    field: { type: "number" as const, key: "data", name: "값" },
    database: { id: "ops", path: "ops.md", fieldsRev: "one" },
    state: "invalid" as const,
    typed: "bad",
    value: null,
    was: null,
  };
  act(() => useRowChanges.setState({ changes: { a: draft, b: { ...draft, row: "b", path: "b.md" } } }));
  for (const file of ["a.md", "b.md"]) {
    const action = screen.getByRole("button", { name: new RegExp("버리기.*" + file + ".*data") });
    expect(action).toHaveAccessibleDescription(/bad/);
  }
  act(() => useRowChanges.setState({ changes: { a: draft, b: { ...draft, row: "b" } } }));
  for (const id of ["a", "b"]) {
    for (const verb of ["버리기", "다시 고치기"]) {
      expect(screen.getByRole("button", { name: verb + " · a.md · data · " + id })).toHaveAccessibleDescription(/bad/);
    }
  }
});
