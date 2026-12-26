import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { DatabaseDefinition, View } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { NotesWire } from "../test-wire";
import { FieldsDialog } from "./FieldsDialog";

const options = [
  { value: "a", name: "첫째" },
  { value: "b", name: "둘째" },
];
const view: View = {
  id: "all",
  name: "전체",
  type: "table",
  columns: ["due"],
  filters: [{ key: "due", op: "empty" }],
  sort: [],
};
const definition: DatabaseDefinition = {
  id: "ops",
  rev: "1",
  fieldsRev: "1",
  fields: [
    { key: "due", name: "기한", type: "date" },
    { key: "state", name: "상태", type: "status", options },
  ],
  views: [
    view,
    {
      ...view,
      id: "week",
      name: "이번 주",
      type: "board",
      groupBy: "state",
      filters: [],
      sort: [{ key: "due", dir: "desc" }],
    },
  ],
};
let wire: NotesWire;
const writes = () => wire.requests("notes.database_update");
beforeEach(async () => {
  wire = new NotesWire();
  wire.handlers["notes.database_update"] = () => ({ definition });
  render(
    <RpcProvider client={wire.client}>
      <FieldsDialog path="page.md" definition={definition} active="all" onClose={vi.fn()} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
});
const scroll = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollIntoView");
afterEach(() => {
  cleanup();
  if (scroll) Object.defineProperty(HTMLElement.prototype, "scrollIntoView", scroll);
  else Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
});
const button = (name: string) => screen.getByRole("button", { name });
const edit = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });
test("suggest a key until overridden, reject reserved or taken keys and show the new field here", async () => {
  fireEvent.click(button("속성 추가"));
  edit("이름", "작업 이름");
  expect(screen.getByLabelText("키")).toHaveValue("작업-이름");
  for (const key of ["yes", "title", "due"]) {
    edit("키", key);
    expect(button("적용")).toBeDisabled();
  }
  edit("키", "task");
  edit("이름", "일");
  fireEvent.click(button("적용"));
  await waitFor(() =>
    expect(writes()).toEqual([
      {
        path: "page.md",
        id: "ops",
        rev: "1",
        change: { kind: "add_field", view: "all", field: { type: "text", name: "일", key: "task" } },
      },
    ]),
  );
});
test("a grouped field is protected and deletion lists exactly the affected views", async () => {
  const group = within(screen.getByRole("group", { name: "상태" }));
  expect(group.getByRole("button", { name: "속성 삭제" })).toBeDisabled();
  expect(group.getByText(/이번 주/)).toBeVisible();
  fireEvent.click(within(screen.getByRole("group", { name: "기한" })).getByRole("button", { name: "속성 삭제" }));
  expect(
    await screen.findByText(
      "‘기한’ 속성을 정의에서 지웁니다. 노트에 적힌 값은 남고, 같은 키로 다시 추가하면 보입니다. 이 속성을 쓰는 필터와 정렬도 빠집니다: 전체, 이번 주.",
    ),
  ).toBeVisible();
  expect(writes()).toHaveLength(0);
  fireEvent.click(button("삭제"));
  await waitFor(() => expect(writes()[0]?.change).toEqual({ kind: "remove_field", key: "due" }));
});
test("reordering, adding and renaming options keeps stored values and sends one list", async () => {
  fireEvent.click(button("선택지"));
  fireEvent.click(screen.getAllByRole("button", { name: "아래로" })[0]!);
  edit("선택지 1 이름", "앞");
  fireEvent.click(button("선택지 추가"));
  edit("선택지 3 이름", "뒤");
  fireEvent.click(button("적용"));
  await waitFor(() =>
    expect(writes()[0]?.change).toEqual({
      kind: "set_options",
      key: "state",
      options: [{ value: "b", name: "앞" }, options[0], { value: "뒤", name: "뒤" }],
    }),
  );
});
test("deleting an option requires consent before applying", async () => {
  fireEvent.click(button("선택지"));
  fireEvent.click(screen.getAllByRole("button", { name: "선택지 삭제" })[0]!);
  expect(await screen.findByText("이 선택지를 쓰는 행의 값은 그대로 남고 확인 필요로 보입니다.")).toBeVisible();
  fireEvent.click(button("삭제"));
  expect(writes()).toHaveLength(0);
  fireEvent.click(button("적용"));
  await waitFor(() =>
    expect(writes()[0]?.change).toEqual({ kind: "set_options", key: "state", options: options.slice(1) }),
  );
});

test("renaming keeps key and type read-only, and a removed target blocks reapplication", async () => {
  wire.handlers["notes.database_update"] = () => {
    throw new RpcError("notes.state_changed", { what: "definition", current: null });
  };
  wire.handlers["notes.database_view"] = () => ({
    id: "ops",
    path: "page.md",
    definition: { ...definition, rev: "2", fields: [] },
  });
  fireEvent.click(within(screen.getByRole("group", { name: "기한" })).getByText("이름 바꾸기"));
  expect(screen.queryByLabelText("키")).toBeNull();
  expect(screen.queryByLabelText("형")).toBeNull();
  edit("이름", "마감");
  fireEvent.click(button("적용"));
  await screen.findByText("이 속성이 없어졌습니다.");
  expect(screen.getByLabelText("이름")).toHaveValue("마감");
  expect(button("적용")).toBeDisabled();
  expect(writes()).toEqual([
    { id: "ops", path: "page.md", rev: "1", change: { kind: "rename_field", key: "due", name: "마감" } },
  ]);
});
test("a new selection field gets distinct stable values even for equal labels", async () => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
  fireEvent.click(button("속성 추가"));
  edit("이름", "분류");
  fireEvent.keyDown(screen.getByLabelText("형"), { key: "Enter" });
  fireEvent.keyDown(await screen.findByRole("option", { name: "선택" }), { key: "Enter" });
  for (const n of [1, 2]) {
    fireEvent.click(button("선택지 추가"));
    edit("선택지 " + n + " 이름", "새 일");
  }
  fireEvent.click(button("적용"));
  await waitFor(() =>
    expect(writes()[0]?.change).toEqual({
      kind: "add_field",
      view: "all",
      field: {
        key: "분류",
        name: "분류",
        type: "select",
        options: [
          { value: "새-일", name: "새 일" },
          { value: "새-일-2", name: "새 일" },
        ],
      },
    }),
  );
});
