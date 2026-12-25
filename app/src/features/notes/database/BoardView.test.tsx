import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { Field, Row } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useToasts } from "../../../ui";
import { NotesWire } from "../test-wire";
import { DatabaseBlock } from "./DatabaseBlock";
import { changeValue, useRowChanges } from "./rowChanges";

const field: Field = {
  type: "status",
  key: "state",
  name: "상태",
  options: [
    { value: "doing", name: "진행 중" },
    { value: "done", name: "완료" },
  ],
};
const row = (title: string, value: string | null = "doing"): Row => ({
  path: title + ".md",
  title,
  id: title,
  cells: { state: { value, issue: null } },
  problem: null,
});
const group = (option: string | null, ...rows: Row[]) => ({ option, rows, count: rows.length, nextCursor: null });
const before = () => [group("doing", row("점검"), row("나")), group("done", row("끝", "done")), group(null)];
let groups = before();
let wire: NotesWire;
let fields: Field[];
const open = vi.fn();
const writes = () => wire.requests("notes.row_update");
const card = (title: string) => screen.getByRole("button", { name: title });
const at = (x: number) => ({ clientX: x, clientY: 60, pointerId: 1, button: 0 });
const start = (title = "점검") => {
  fireEvent.pointerDown(card(title), at(100));
  fireEvent.pointerMove(window, at(300));
};
let rev = 1;
function refresh() {
  const next = String(++rev);
  act(() => wire.emit("notes.changed", { rev: next, paths: [], databases: true }, next));
}
beforeEach(() => {
  wire = new NotesWire();
  groups = before();
  fields = [field, { type: "text", key: "memo", name: "메모" }];
  wire.handlers["notes.database_view"] = () => ({
    id: "ops",
    path: "ops.md",
    view: "board",
    definition: {
      id: "ops",
      fieldsRev: "one",
      fields,
      views: [{ id: "board", name: "보드", type: "board", groupBy: "state", columns: ["memo"], filters: [] }],
    },
    total: 1000,
    count: groups.reduce((n, g) => n + g.count, 0),
    groups,
  });
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this.hasAttribute("data-board-column")) return new DOMRect(Number(this.dataset.boardColumn) * 264, 0, 264, 320);
    return new DOMRect(0, 0, 800, 320);
  });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  useRowChanges.setState({ changes: {} });
  open.mockClear();
});
async function show() {
  render(
    <RpcProvider client={wire.client}>
      <DatabaseBlock path="ops.md" text={() => ""} onSource={vi.fn()} onOpen={open} />
    </RpcProvider>,
  );
  return screen.findByRole("region", { name: "데이터베이스의 보드" });
}
test("daemon order, counts, empty values, unknown options and a suggested repair", async () => {
  const odd = row("이름", "진행중");
  odd.cells.state!.issue = { kind: "unknown", items: ["진행중"], suggest: "doing" };
  groups[2] = group(null, odd);
  const board = await show();
  expect(
    within(board)
      .getAllByRole("group")
      .map((el) => el.getAttribute("aria-label")),
  ).toEqual(["진행 중 2", "완료 1", "미지정 1"]);
  expect(within(board).getAllByText("–")).toHaveLength(4);
  expect(screen.getByText("확인 필요 · 진행중")).toBeVisible();
  expect(writes()).toHaveLength(0);
  fireEvent.click(screen.getByText("‘진행 중’으로 고치기"));
  await waitFor(() => expect(writes()[0]).toMatchObject({ change: { was: "진행중", value: "doing" } }));
});
test("one tab stop, arrows, open and a menu move stay on the card until the new answer", async () => {
  let finish!: () => void;
  wire.handlers["notes.row_update"] = () =>
    new Promise((resolve) => {
      finish = () => {
        groups = [group("doing", row("점검")), group("done", row("나", "done")), group(null)];
        resolve({ path: "나.md", row: "나", value: "done", left: null });
      };
    });
  const board = await show();
  expect(board.querySelectorAll('[tabindex="0"]')).toHaveLength(1);
  act(() => card("점검").focus());
  const key = (key: string) => fireEvent.keyDown(document.activeElement!, { key });
  key("ArrowRight");
  expect(card("끝")).toHaveFocus();
  key("ArrowLeft");
  key("ArrowDown");
  key("ArrowUp");
  key("ArrowDown");
  expect(card("나")).toHaveFocus();
  key("Enter");
  expect(open).toHaveBeenCalledWith("나.md");
  key("ContextMenu");
  fireEvent.click(await screen.findByRole("menuitem", { name: "다른 열로 이동…" }));
  await screen.findByRole("listbox");
  expect(screen.getByRole("option", { selected: true })).toHaveTextContent("진행 중");
  key("ArrowDown");
  key("Enter");
  await screen.findByText("‘완료’로 옮기는 중");
  expect(within(screen.getByRole("group", { name: "진행 중 2" })).getByRole("button", { name: "나" })).toHaveFocus();
  start("나");
  expect(screen.queryByTestId("dragged-card")).toBeNull();
  fireEvent.pointerUp(window, at(300));
  await waitFor(() => expect(writes()).toHaveLength(1));
  await act(async () => finish());
  await screen.findByRole("group", { name: "진행 중 1" });
  expect(card("나")).toHaveFocus();
  expect(writes()[0]).toMatchObject({ change: { kind: "set", key: "state", was: "doing", value: "done" } });
});
test("unread and broken rows cannot move, nor can a disconnected board", async () => {
  const a = row("점검");
  a.cells.state!.issue = { kind: "unread", raw: "[]", line: 2 };
  const b = row("나");
  b.problem = { kind: "bad_row_id" };
  groups[0] = group("doing", a, b);
  await show();
  for (const name of ["점검", "나"]) {
    start(name);
    expect(screen.queryByTestId("dragged-card")).toBeNull();
    fireEvent.pointerUp(window, at(300));
    fireEvent.keyDown(card(name), { key: "F10", shiftKey: true });
    expect(await screen.findByRole("menuitem", { name: "다른 열로 이동…" })).toHaveAttribute("aria-disabled", "true");
    fireEvent.keyDown(document.activeElement!, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  }
  act(() => wire.close());
  expect(screen.getByText("데몬에 연결되면 바꿀 수 있습니다.")).toBeVisible();
  start("끝");
  fireEvent.pointerUp(window, at(100));
  expect(writes()).toHaveLength(0);
});
test("a drag keeps its original was through a refresh and a refusal survives disappearance", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.state_changed", { what: "value", current: "done" });
  };
  await show();
  start();
  expect(screen.getByTestId("dragged-card")).toBeVisible();
  groups = [group("doing"), group("done", row("점검", "done")), group(null)];
  refresh();
  await screen.findByRole("group", { name: "진행 중 0" });
  fireEvent.pointerUp(window, at(600));
  await screen.findByText("‘점검’의 상태가 다른 곳에서 ‘완료’로 바뀌었습니다.");
  expect(writes()[0]).toMatchObject({ change: { was: "doing", value: null } });
  groups = before();
  groups[0] = group("doing");
  refresh();
  await waitFor(() => expect(screen.queryByRole("button", { name: "점검" })).toBeNull());
  fireEvent.click(screen.getByText("그대로 두기"));
  expect(screen.queryByText(/다른 곳에서/)).toBeNull();
});
test.each(["row", "column"])("removing the %s during a drag cannot redirect the write", async (what) => {
  const push = vi.spyOn(useToasts.getState(), "push");
  await show();
  start();
  if (what === "row") groups[0] = group("doing");
  else groups.splice(1, 1);
  refresh();
  await waitFor(() =>
    expect(screen.queryByRole("group", { name: what === "row" ? "진행 중 2" : "완료 1" })).toBeNull(),
  );
  fireEvent.pointerUp(window, at(300));
  if (what === "row")
    expect(push).toHaveBeenCalledWith(expect.objectContaining({ title: "‘점검’이 그사이 목록에서 없어졌습니다." }));
  expect(screen.queryByTestId("dragged-card")).toBeNull();
  expect(writes()).toHaveLength(0);
});
test("a late save clears an open_unsaved line and a removed choice hides retry", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.open_unsaved");
  };
  await show();
  start();
  fireEvent.pointerUp(window, at(300));
  await screen.findByText("다시 시도");
  fields = [{ ...field, options: [] }];
  refresh();
  await waitFor(() => expect(screen.queryByText("다시 시도")).toBeNull());
  expect(screen.getByText(/그 창에서 저장한 뒤/)).toBeVisible();
  fields = [field];
  groups = [group("doing"), group("done", row("점검", "done")), group(null)];
  refresh();
  await waitFor(() => expect(screen.queryByText("그대로 두기")).toBeNull());
  expect(writes()).toHaveLength(1);
});
test("a thousand cards render at most eighty", async () => {
  groups[0] = group("doing", ...Array.from({ length: 1000 }, (_, i) => row("점검" + i)));
  const board = await show();
  const cards = board.querySelectorAll("[data-board-card]");
  expect(cards.length).toBeGreaterThan(0);
  expect(cards.length).toBeLessThanOrEqual(80);
});

test("an offscreen refusal remains across remounts, with three lines until expanded", async () => {
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.state_changed", { what: "value", current: "done" });
  };
  await show();
  await act(async () => {
    for (let i = 0; i < 5; i++)
      await changeValue(
        wire.client,
        {
          path: i + ".md",
          row: null,
          title: "다른" + i,
          field,
          was: null,
          value: "doing",
          database: { path: "ops.md", id: "ops", fieldsRev: "one" },
        },
        async () => true,
      );
  });
  cleanup();
  await show();
  expect(screen.getAllByText("‘진행 중’으로 바꾸기")).toHaveLength(3);
  fireEvent.click(screen.getByText("외 2개"));
  expect(screen.getAllByText("그대로 두기")).toHaveLength(5);
  fireEvent.click(screen.getAllByText("‘진행 중’으로 바꾸기")[4]!);
  await waitFor(() => expect(writes()[5]).toMatchObject({ path: "4.md", change: { was: "done", value: "doing" } }));
});

test("a refresh while finding a column keeps the composition and Escape returns to the card", async () => {
  fields = [
    {
      ...field,
      options: [...field.options!, ...Array.from({ length: 7 }, (_, i) => ({ name: "항목" + i, value: "item" + i }))],
    },
  ];
  await show();
  fireEvent.keyDown(card("점검"), { key: "ContextMenu" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "다른 열로 이동…" }));
  const input = await screen.findByRole("combobox");
  fireEvent.compositionStart(input);
  fireEvent.change(input, { target: { value: "완" } });
  fields = [field];
  groups[1] = group("done");
  refresh();
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 });
  await screen.findByRole("group", { name: "완료 0" });
  expect(input).toHaveFocus();
  fireEvent.compositionEnd(input);
  fireEvent.keyDown(input, { key: "Escape" });
  expect(card("점검")).toHaveFocus();
  expect(writes()).toHaveLength(0);
});

test("the same place gets focus when a filter removes the moved card", async () => {
  wire.handlers["notes.row_update"] = () => {
    groups[0] = group("doing", row("나"));
    return { path: "점검.md", row: "점검", value: "done", left: { key: "state", op: "is", value: "doing" } };
  };
  await show();
  start();
  fireEvent.pointerUp(window, at(300));
  await waitFor(() => expect(card("나")).toHaveFocus());
  expect(writes()).toHaveLength(1);
});

test("a card shows hidden characters and URLs as text", async () => {
  fields = [field, { type: "url", key: "memo", name: "주소" }];
  const odd = row("<img>\u202E");
  odd.cells.memo = { value: "https://example.com/", issue: null };
  groups[0] = group("doing", odd);
  const board = await show();
  expect(card("<img>\\u202E")).toBeVisible();
  expect(within(board).getByText("https://example.com/")).toBeVisible();
  expect(board.querySelector("img,a")).toBeNull();
  expect(within(board).queryByRole("button", { name: "열기" })).toBeNull();
  expect(writes()).toHaveLength(0);
});
