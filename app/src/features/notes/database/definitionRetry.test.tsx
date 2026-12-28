import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { DatabaseDefinition, View } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { NotesWire } from "../test-wire";
import { FieldsDialog } from "./FieldsDialog";
import { freeId, validKey } from "./ids";
import { cellsReady, finishCells, releaseCells } from "./rowChanges";
import { ViewDialog } from "./ViewDialog";

const options = [
  { name: "첫째", value: "a" },
  { name: "둘째", value: "b" },
  { name: "셋째", value: "c" },
];
const view: View = {
  id: "v",
  type: "table",
  name: "전체",
  columns: ["memo"],
  filters: [
    { key: "memo", op: "contains", value: "원래" },
    { key: "tags2", op: "any", value: ["a", "b"] },
  ],
  sort: [],
};
const base: DatabaseDefinition = {
  id: "db",
  rev: "1",
  fieldsRev: "1",
  fields: [
    { key: "memo", type: "text", name: "메모" },
    { key: "tags2", type: "multi", name: "구분", options },
  ],
  views: [view],
};
let wire: NotesWire;
const writes = () => wire.requests("notes.database_update");
const close = vi.fn();
const button = (name: string) => screen.getByRole("button", { name });
const change = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
async function show(latest: DatabaseDefinition, mode: "view" | "delete" | "fields" = "view", opening = base) {
  wire = new NotesWire();
  close.mockClear();
  wire.handlers["notes.database_update"] = ({ rev }) => {
    if (rev === "1") throw new RpcError("notes.state_changed", { what: "definition", current: null });
    return { definition: latest };
  };
  wire.handlers["notes.database_view"] = () => ({ path: "db.md", id: "db", definition: { ...latest, rev: "2" } });
  const props = { definition: opening, path: "db.md", onClose: close };
  render(
    <RpcProvider client={wire.client}>
      {mode === "fields" ? (
        <FieldsDialog {...props} active="v" />
      ) : (
        <ViewDialog {...props} type="table" view={opening.views[0]} remove={mode === "delete"} />
      )}
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
}
async function conflict() {
  fireEvent.click(button("적용"));
  await screen.findByText(/다른 곳에서 정의가/);
  expect(writes()).toHaveLength(1);
}
afterEach(async () => {
  cleanup();
  // Radix restores focus on the next task, before Vitest tears down the document.
  await new Promise((resolve) => setTimeout(resolve, 0));
});
test.each(["view", "delete"] as const)("held Enter across a fast %s refusal is never consent", async (mode) => {
  await show({ ...base, views: [{ ...view, name: "새 이름" }] }, mode);
  if (mode === "view") change("이름", "바꾸기");
  const submit = button(mode === "view" ? "적용" : "삭제");
  act(() => submit.focus());
  fireEvent.keyDown(submit, { key: "Enter", code: "Enter" });
  fireEvent.click(submit);
  // Capture focus when the refusal first appears, before a later effect can move it.
  const focusAtRefusal = await waitFor(() => {
    screen.getByText(/다른 곳에서 정의가/);
    return document.activeElement;
  });
  const again = button("적용");
  if (mode === "delete") {
    const cancel = button("취소");
    expect(focusAtRefusal).toBe(cancel);
    expect(cancel).toHaveFocus();
    if (fireEvent.keyDown(cancel, { key: "Enter", code: "Enter", repeat: true })) fireEvent.click(cancel);
    expect(close).not.toHaveBeenCalled();
  } else expect(screen.getByText(/양쪽에서 바꾼 항목/)).toHaveTextContent("보기 이름");
  expect(screen.getByText(/새 이름/, { selector: "li" })).toBeVisible();
  if (fireEvent.keyDown(again, { key: "Enter", code: "Enter", repeat: true })) fireEvent.click(again);
  await act(async () => {});
  expect(writes()).toHaveLength(1);
  fireEvent.keyUp(mode === "delete" ? button("취소") : again, { key: "Enter", code: "Enter" });
  act(() => again.focus());
  if (fireEvent.keyDown(again, { key: "Enter", code: "Enter" })) fireEvent.click(again);
  await waitFor(() => expect(writes()[1]).toMatchObject({ rev: "2" }));
});
test("retrying a rename preserves another window's new filters, sort and columns", async () => {
  const other: View = {
    ...view,
    columns: ["tags2"],
    filters: [...view.filters, { key: "title", op: "contains", value: "새 조건" }],
    sort: [{ key: "title", dir: "desc" }],
  };
  await show({ ...base, views: [other] });
  change("이름", "진행");
  await conflict();
  fireEvent.click(button("적용"));
  await waitFor(() => expect(writes()[1]).toMatchObject({ rev: "2", change: { view: { ...other, name: "진행" } } }));
});
test("reordering choices never brings back deleted choices or rolls back remote labels", async () => {
  await show(
    {
      ...base,
      fields: [
        base.fields[0]!,
        { ...base.fields[1]!, options: [{ value: "a", name: "변경" }, options[1]!, { name: "더함", value: "d" }] },
      ],
    },
    "fields",
  );
  fireEvent.click(button("선택지"));
  fireEvent.click(screen.getAllByRole("button", { name: "아래로" })[0]!);
  await conflict();
  fireEvent.click(button("적용"));
  await waitFor(() =>
    expect(writes()[1]?.change).toEqual({
      kind: "set_options",
      key: "tags2",
      options: [options[1], { value: "a", name: "변경" }, { name: "더함", value: "d" }],
    }),
  );
});
test("a removed filter field leaves its original name and typed value available to copy", async () => {
  await show({
    ...base,
    fields: base.fields.slice(1),
    views: [{ ...view, columns: [], filters: view.filters.slice(1) }],
  });
  change("필터 1 값", "복사할 글");
  await conflict();
  expect(screen.getByDisplayValue("복사할 글")).toBeVisible();
  expect(screen.getAllByText(/메모/).length).toBeGreaterThan(0);
  expect(button("적용")).toBeDisabled();
});
test("a removed choice remains visible and removable in a multi filter", async () => {
  await show({ ...base, fields: [base.fields[0]!, { ...base.fields[1]!, options: options.slice(0, 2) }] });
  fireEvent.click(screen.getByLabelText("셋째"));
  await conflict();
  expect(button("적용")).toBeDisabled();
  fireEvent.click(screen.getByLabelText(/셋째/));
  expect(button("적용")).toBeEnabled();
  expect(writes()).toHaveLength(1);
});
test("losing the connection releases the modal with only read-only recovery", async () => {
  await show(base);
  wire.handlers["notes.database_update"] = () => {
    wire.close();
  };
  change("이름", "미확인");
  await act(async () => fireEvent.click(button("적용")));
  try {
    expect(button("취소")).not.toHaveAttribute("aria-disabled", "true");
    expect(screen.getByDisplayValue("미확인")).toBeInTheDocument();
    expect(button("다시 확인")).toBeDisabled();
    fireEvent.click(button("취소"));
    expect(close).toHaveBeenCalledOnce();
  } finally {
    await act(async () => wire.connect());
  }
  expect(writes()).toHaveLength(1);
});
test("joined emoji and backslashes stay raw on edit and retry", async () => {
  const raw = "🧑‍💻\\폴더";
  const original = {
    ...base,
    views: [{ ...view, name: raw, filters: [{ key: "memo", op: "contains" as const, value: raw }] }],
  };
  await show(original, "view", original);
  for (const label of ["이름", "필터 1 값"])
    change(label, (screen.getByLabelText(label) as HTMLInputElement).value + "끝");
  await conflict();
  fireEvent.click(button("적용"));
  await waitFor(() => expect(writes()).toHaveLength(2));
  for (const request of writes())
    expect(request).toMatchObject({
      change: { view: { name: raw + "끝", filters: [{ key: "memo", op: "contains", value: raw + "끝" }] } },
    });
});
test("the proposed key remains valid when devbox is taken", () => {
  const key = freeId("devbox", "field", new Set(["devbox", "field"]));
  expect(validKey(key)).toBe(true);
  expect(key).toBe("field-2");
});
test("choice removal lists the affected view before changing the draft", async () => {
  await show(base, "fields");
  fireEvent.click(button("선택지"));
  fireEvent.click(screen.getAllByRole("button", { name: "선택지 삭제" })[0]!);
  expect(within(screen.getByRole("dialog", { name: "선택지 삭제" })).getByText(/전체/)).toBeVisible();
  expect(writes()).toHaveLength(0);
});

test("a dropped Apply verifies only by reading after reconnect", async () => {
  await show(base);
  wire.handlers["notes.database_update"] = () => {
    wire.close();
  };
  change("이름", "확인");
  await act(async () => fireEvent.click(button("적용")));
  expect(button("다시 확인")).toBeDisabled();
  await act(async () => wire.connect());
  fireEvent.click(button("다시 확인"));
  await screen.findByText("적용하지 못했습니다.");
  expect(writes()).toHaveLength(1);
  expect(wire.requests("notes.database_view")).toHaveLength(1);
  expect(screen.getByLabelText("이름")).toHaveValue("확인");
});
test("raw choice text remains raw while a separate preview exposes escapes", async () => {
  const raw = "🧑‍💻\\폴더";
  const opening = { ...base, fields: [base.fields[0]!, { ...base.fields[1]!, options: [{ name: raw, value: "a" }] }] };
  await show(opening, "fields", opening);
  fireEvent.click(button("선택지"));
  const input = screen.getByLabelText("선택지 1 이름") as HTMLInputElement;
  expect(input.value).toBe(raw);
  expect(screen.getByText(/\\u200D/)).toBeVisible();
  change("선택지 1 이름", input.value + "끝");
  await conflict();
  fireEvent.click(button("적용"));
  await waitFor(() => expect(writes()).toHaveLength(2));
  for (const request of writes())
    expect(request.change).toEqual({ kind: "set_options", key: "tags2", options: [{ name: raw + "끝", value: "a" }] });
});

test("a removed single selection shows the old label and can be cleared", async () => {
  const field = { ...base.fields[1]!, type: "select" as const };
  const single: View = { ...view, filters: [{ key: field.key, op: "is", value: "a" }] };
  const opening = { ...base, views: [single], fields: [base.fields[0]!, field] };
  const latest = { ...opening, fields: [base.fields[0]!, { ...field, options: options.slice(0, 2) }] };
  const scroll = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "scrollIntoView");
  try {
    Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
    await show(latest, "view", opening);
    fireEvent.keyDown(screen.getByLabelText("필터 1 값"), { key: "Enter" });
    fireEvent.keyDown(await screen.findByRole("option", { name: "셋째" }), { key: "Enter" });
    await conflict();
    expect(screen.getByText(/셋째.*없어진 선택지/)).toBeVisible();
    fireEvent.click(button("선택 해제"));
    expect(screen.queryByText(/셋째.*없어진 선택지/)).toBeNull();
    expect(button("적용")).toBeDisabled();
    expect(writes()).toHaveLength(1);
  } finally {
    if (scroll) Object.defineProperty(HTMLElement.prototype, "scrollIntoView", scroll);
    else Reflect.deleteProperty(HTMLElement.prototype, "scrollIntoView");
  }
});

test("a shared deletion blocks Apply when the survivor changed operator", async () => {
  const survivor = { key: "title", op: "contains" as const, value: "B" };
  const before = {
    ...view,
    filters: [
      { ...survivor, value: "A" },
      { ...survivor, op: "is" as const },
    ],
  };
  await show({ ...base, views: [{ ...view, filters: [survivor] }] }, "view", { ...base, views: [before] });
  fireEvent.click(screen.getAllByRole("button", { name: "필터 삭제" })[0]!);
  await conflict();
  expect(button("적용")).toBeDisabled();
  expect(screen.getByLabelText("필터 1 값")).toHaveValue("B");
  fireEvent.click(button("적용"));
  expect(writes()).toHaveLength(1);
});
test("a repeated multi value stays editable through a concurrent rename", async () => {
  const repeated = { ...view, filters: [{ key: "tags2", op: "any" as const, value: ["a", "b", "a"] }] };
  await show({ ...base, views: [{ ...repeated, name: "변경" }] }, "view", { ...base, views: [repeated] });
  fireEvent.click(screen.getByLabelText("첫째"));
  fireEvent.click(screen.getByLabelText("첫째"));
  await conflict();
  expect(screen.getByLabelText("첫째")).toBeChecked();
  expect(screen.getByLabelText("둘째")).toBeChecked();
  expect(screen.getByLabelText("이름")).toHaveValue("변경");
  fireEvent.click(screen.getByLabelText("셋째"));
  expect(writes()).toHaveLength(1);
  fireEvent.click(button("적용"));
  await waitFor(() =>
    expect(writes()[1]).toMatchObject({
      rev: "2",
      change: { view: { name: "변경", filters: [{ value: ["b", "a", "c"] }] } },
    }),
  );
});

test("an option removal needs fresh consent for another affected filter", async () => {
  const added: View = {
    ...view,
    id: "other",
    name: "추가한 보기",
    filters: [{ key: "tags2", op: "any", value: ["a"] }],
  };
  await show({ ...base, views: [view, added] }, "fields");
  fireEvent.click(button("선택지"));
  fireEvent.click(screen.getAllByRole("button", { name: "선택지 삭제" })[0]!);
  fireEvent.click(within(screen.getByRole("dialog", { name: "선택지 삭제" })).getByRole("button", { name: "삭제" }));
  await conflict();
  await act(async () => {
    fireEvent.click(button("적용"));
  });
  expect(writes()).toHaveLength(1);
  const ask = within(screen.getByRole("dialog", { name: "선택지 삭제" }));
  expect(ask.getByText(/추가한 보기/)).toBeVisible();
  fireEvent.click(ask.getByRole("button", { name: "삭제" }));
  await waitFor(() => expect(writes()).toHaveLength(2));
});
test("an unchecked filter is described as unchecked", async () => {
  const now = { ...base, fields: [...base.fields, { key: "ok", name: "확인", type: "checkbox" as const }] };
  await show({ ...now, views: [{ ...view, filters: [{ key: "ok", op: "is", value: "false" }] }] }, "view", now);
  change("이름", "제목");
  await conflict();
  expect(screen.getByText(/체크 안 됨/, { selector: "li" })).toBeVisible();
});

test("a definition draft vetoes closing before submit and after refusal", async () => {
  await show(base);
  change("이름", "다른 이름");
  expect.soft(cellsReady()).toBe(false);
  await conflict();
  expect(cellsReady()).toBe(false);
});
test("a prepared close freezes definition submission", async () => {
  await show(base);
  const owner = Symbol();
  try {
    await act(async () => {
      await finishCells(owner);
    });
    fireEvent.click(button("적용"));
    expect(writes()).toHaveLength(0);
  } finally {
    act(() => releaseCells(owner));
  }
});
