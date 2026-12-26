import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { DatabaseDefinition, Field, Filter, View } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { NotesWire } from "../test-wire";
import { opsFor } from "./definitionChange";
import { ViewDialog } from "./ViewDialog";

const options = [
  { value: "a", name: "갑" },
  { value: "b", name: "을" },
];
const fields: Field[] = (["text", "url", "date", "number", "checkbox", "select", "status", "multi"] as const).map(
  (type) => ({ type, key: type, name: type, ...(["select", "status", "multi"].includes(type) ? { options } : {}) }),
);
const view: View = { type: "table", name: "전체", id: "all", columns: ["text", "date"], sort: [], filters: [] };
const definition: DatabaseDefinition = { rev: "a", id: "ops", fieldsRev: "f", views: [view], fields };
const close = vi.fn();
let wire: NotesWire;
const writes = () => wire.requests("notes.database_update");
beforeEach(() => {
  wire = new NotesWire();
  wire.handlers["notes.database_update"] = () => ({ definition });
  close.mockReset();
});
const scroll = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollIntoView");
afterEach(() => {
  cleanup();
  if (scroll) Object.defineProperty(HTMLElement.prototype, "scrollIntoView", scroll);
  else Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
});
async function show(filters: Filter[] = [], add = false) {
  render(
    <RpcProvider client={wire.client}>
      <ViewDialog
        path="page.md"
        definition={definition}
        view={add ? undefined : { ...view, filters }}
        type={add ? "board" : "table"}
        onClose={close}
      />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
}
const button = (name: string) => screen.getByRole("button", { name });
const edit = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
test("every field has its own operators and typed values, even when hidden", async () => {
  for (const [kind, ops] of Object.entries(opsFor)) {
    const allowed =
      kind === "multi"
        ? ["any", "all"]
        : ["date", "number"].includes(kind)
          ? ["is", "before", "after", "between"]
          : ["text", "url", "title"].includes(kind)
            ? ["is", "contains"]
            : ["is"];
    expect([...new Set(ops.map((o) => o.op))]).toEqual([...allowed, "empty", "filled"]);
  }
  const filters: Filter[] = [
    { key: "title", op: "is", value: "제목" },
    { key: "text", op: "contains", value: "가" },
    { key: "url", op: "filled" },
    { key: "number", op: "between", value: ["1", "2"] },
    { key: "date", op: "after", value: "2026-12-24" },
    { key: "checkbox", op: "is", value: "false" },
    { key: "status", op: "is", value: "b" },
    { key: "select", op: "is", value: "a" },
    { key: "multi", op: "all", value: ["b"] },
  ];
  await show(filters);
  expect(screen.getByLabelText("필터 5 값")).toHaveAttribute("type", "date");
  expect(screen.getByLabelText("필터 6 조건")).toHaveTextContent("체크 안 됨");
  expect(screen.getByLabelText("필터 7 값")).toHaveTextContent("을");
  fireEvent.click(screen.getByLabelText("갑"));
  edit("필터 4 끝", "1e");
  expect(button("적용")).toBeDisabled();
  expect(screen.getByText(/숫자만/)).toBeVisible();
  edit("필터 4 끝", "3");
  fireEvent.click(button("정렬 추가"));
  fireEvent.click(screen.getAllByRole("button", { name: "아래로" })[0]!);
  fireEvent.click(button("적용"));
  await waitFor(() => expect(close).toHaveBeenCalled());
  expect(writes()).toEqual([
    {
      path: "page.md",
      id: "ops",
      rev: "a",
      change: {
        kind: "set_view",
        origins: { filters: filters.map((_, i) => i), sort: [null] },
        view: {
          ...view,
          columns: ["date", "text"],
          filters: filters.map((f) =>
            f.key === "number" ? { ...f, value: ["1", "3"] } : f.key === "multi" ? { ...f, value: ["b", "a"] } : f,
          ),
          sort: [{ key: "title", dir: "asc" }],
        },
      },
    },
  ]);
});
test("add board starts with all columns and the first status", async () => {
  await show([], true);
  fireEvent.click(button("적용"));
  await waitFor(() => expect(close).toHaveBeenCalled());
  expect(writes()[0]?.change).toEqual({
    kind: "add_view",
    view: { ...view, id: "보드", name: "보드", type: "board", groupBy: "status", columns: fields.map((f) => f.key) },
  });
});
test.each([true, false])(
  "a conflict keeps the draft until explicit retry, target still present %s",
  async (present) => {
    wire.handlers["notes.database_update"] = ({ rev }) => {
      if (rev === "a") throw new RpcError("notes.state_changed", { what: "definition", current: null });
      return { definition };
    };
    wire.handlers["notes.database_view"] = () => ({
      path: "page.md",
      id: "ops",
      definition: { ...definition, rev: "b", views: present ? [view] : [] },
    });
    await show([{ key: "text", op: "contains", value: "전" }]);
    edit("필터 1 값", "후");
    act(() => wire.emit("notes.changed", { rev: "b", databases: true, paths: [] }));
    expect(writes()).toHaveLength(0);
    fireEvent.click(button("적용"));
    await screen.findByText(present ? /다른 곳에서 정의가/ : /이 보기가 없어졌습니다/);
    expect(screen.getByLabelText("필터 1 값")).toHaveValue("후");
    expect(writes()).toHaveLength(1);
    if (!present) {
      expect(button("적용")).toBeDisabled();
      return;
    }
    fireEvent.click(button("적용"));
    await waitFor(() =>
      expect(writes()[1]).toMatchObject({
        rev: "b",
        change: { view: { filters: [{ key: "text", op: "contains", value: "후" }] } },
      }),
    );
  },
);
test("an unknown result offers only a read, never a second update", async () => {
  wire.handlers["notes.database_update"] = () => {
    throw new RpcError("internal");
  };
  wire.handlers["notes.database_view"] = () => {
    throw new RpcError("notes.busy");
  };
  await show();
  edit("이름", "수정");
  fireEvent.click(button("적용"));
  await screen.findByText("저장됐는지 확인하지 못했습니다.");
  wire.handlers["notes.database_view"] = () => ({
    id: "ops",
    path: "page.md",
    definition: { ...definition, views: [{ ...view, name: "수정" }] },
  });
  fireEvent.click(button("다시 확인"));
  await waitFor(() => expect(close).toHaveBeenCalled());
  expect(writes()).toHaveLength(1);
});

test("changing the filter field clears the condition and the value, including on a hidden checkbox", async () => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
  await show([{ key: "text", op: "contains", value: "옛 글" }]);
  const choose = async (label: string, name: string) => {
    fireEvent.keyDown(screen.getByLabelText(label), { key: "Enter" });
    fireEvent.keyDown(await screen.findByRole("option", { name }), { key: "Enter" });
  };
  await choose("필터 1 속성", "checkbox");
  expect(screen.getByLabelText("필터 1 조건")).toHaveTextContent("조건");
  expect(screen.queryByDisplayValue("옛 글")).toBeNull();
  expect(button("적용")).toBeDisabled();
  await choose("필터 1 조건", "체크 안 됨");
  fireEvent.click(button("적용"));
  await waitFor(() =>
    expect(writes()[0]).toMatchObject({
      change: { view: { filters: [{ key: "checkbox", op: "is", value: "false" }] } },
    }),
  );
});
test("composition, disconnection and an outstanding Apply cannot submit a second edit", async () => {
  let complete!: () => void;
  wire.handlers["notes.database_update"] = () =>
    new Promise((done) => {
      complete = () => done({ definition });
    });
  await show();
  const input = screen.getByLabelText("이름");
  fireEvent.compositionStart(input);
  edit("이름", "진행 중");
  fireEvent.click(button("적용"));
  fireEvent.keyDown(input, { key: "Escape", isComposing: true });
  expect(close).not.toHaveBeenCalled();
  fireEvent.compositionEnd(input);
  fireEvent.keyUp(input, { key: "Escape" });
  expect(writes()).toHaveLength(0);
  act(() => wire.close());
  expect(button("적용")).toBeDisabled();
  await act(async () => wire.connect());
  const apply = button("적용");
  act(() => apply.focus());
  fireEvent.click(apply);
  fireEvent.click(apply);
  expect(apply).toHaveAttribute("aria-disabled", "true");
  expect(apply).toHaveFocus();
  await waitFor(() => expect(writes()).toHaveLength(1));
  await act(async () => complete());
  expect(close).toHaveBeenCalledOnce();
});
