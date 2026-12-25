import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { watchInput } from "../../../workbench/input";
import { NotesWire } from "../test-wire";
import { AttachNote } from "./AttachNote";

const method = "notes.row_attach";
const database = { path: "ops.md", id: "ops", fieldsRev: "a" };
const made = { path: "old.md", id: "점검" };
const added = vi.fn(async (_row: unknown, _name: string, _here: () => boolean) => {});
let wire: NotesWire;
const first = { key: "status", value: "doing", raw: "doing" };
const second = { key: "status", value: "진행 중", raw: "진행 중" };
beforeEach(() => {
  added.mockClear();
  wire = new NotesWire();
  wire.handlers[method] = () => made;
  wire.handlers["notes.templates"] = () => ({ items: [], folder: "서식" });
  wire.handlers["search.notes"] = () => ({
    items: [
      { path: "old.md", title: "점검" },
      { path: "서식/one.md", title: "양식" },
      { path: "other.md", title: "기존" },
    ],
    truncated: false,
  });
});
afterEach(cleanup);
async function show(total = 1) {
  render(
    <RpcProvider client={wire.client}>
      <AttachNote
        database={database}
        total={total}
        onClose={() => {}}
        onMade={added}
        fields={[{ key: "status", name: "상태", type: "status", options: [{ value: "doing", name: "진행 중" }] }]}
        groups={[
          {
            count: 1,
            more: false,
            option: null,
            rows: [{ id: "b", path: "other.md", title: "기존", problem: null, cells: {} }],
          },
        ]}
      />
    </RpcProvider>,
  );
  fireEvent.change(await screen.findByRole("textbox", { name: "노트 찾기" }), { target: { value: "점검" } });
  const old = await screen.findByRole("button", { name: /old.md/ });
  if (total === 1) await waitFor(() => expect(old).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(old);
  return screen.getByRole("button", { name: "추가" });
}
test("templates and known rows are locked and an empty note is attached once", async () => {
  const add = await show();
  for (const name of [/템플릿은 행이 될 수 없습니다/, /이미 행입니다/])
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(add);
  await waitFor(() => expect(added).toHaveBeenCalledOnce());
  expect(wire.requests(method)).toEqual([{ database, ...made, seen: [] }]);
});
test("a row outside the loaded view also gets the membership label", async () => {
  wire.handlers["notes.row"] = () => ({ database: "ops", row: made });
  await show(2);
  const old = await screen.findByRole("button", { name: /old.md.*이미 행입니다/ });
  expect(old).toHaveAttribute("aria-disabled", "true");
  expect(wire.requests("notes.row")).toEqual([{ at: { by: "path", path: "old.md" } }]);
  expect(wire.requests(method)).toHaveLength(0);
});
test("a value written by name needs checking and changed values require a second confirmation", async () => {
  wire.handlers[method] = () => {
    const count = wire.requests(method).length;
    if (count < 3) throw new RpcError("notes.row_has_values", { values: count === 1 ? [first] : [second] });
    return made;
  };
  fireEvent.click(await show());
  await screen.findByText("이 노트에 이미 있는 값입니다. 그대로 행의 값이 됩니다.");
  expect(screen.getByText(/상태 · doing/)).toHaveTextContent("진행 중");
  fireEvent.click(screen.getByRole("button", { name: "그대로 추가" }));
  await screen.findByText(/확인 필요/);
  fireEvent.click(screen.getByRole("button", { name: "그대로 추가" }));
  await waitFor(() => expect(added).toHaveBeenCalledOnce());
  expect(wire.requests(method).map((p) => p.seen)).toEqual([[], [first], [second]]);
});
test.each([
  ["ops", "이미 이 데이터베이스의 행입니다."],
  ["other", "이미 다른 데이터베이스의 행입니다"],
  ["", "이 노트에 devbox-row가 이미 있습니다."],
  ["  ", "이 노트에 devbox-row가 이미 있습니다."],
])("an existing marker for %s stays alone", async (database, text) => {
  wire.handlers[method] = () => {
    throw new RpcError("notes.already_row", { database });
  };
  fireEvent.click(await show());
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(text);
  if (database !== "other") expect(alert).not.toHaveTextContent("지운 뒤");
  expect(wire.requests(method)).toHaveLength(1);
});
test.each(["yes", "no", "unknown"])("a lost reply checks the selected path, %s", async (result) => {
  wire.handlers[method] = () => {
    throw new RpcError("internal");
  };
  const found = { database: "ops", row: made };
  wire.handlers["notes.row"] = () => {
    if (result === "unknown") throw new RpcError("internal");
    return result === "yes" ? found : { database: null, row: null };
  };
  const add = await show();
  fireEvent.click(add);
  if (result === "unknown") {
    const check = await screen.findByRole("button", { name: "다시 확인" });
    wire.handlers["notes.row"] = () => found;
    fireEvent.click(add);
    fireEvent.click(check);
  }
  if (result === "no") await screen.findByText("만들지 못했습니다.");
  else await waitFor(() => expect(added).toHaveBeenCalledOnce());
  expect(wire.requests("notes.row")[0]).toEqual({ at: { by: "path", path: "old.md" } });
  expect(wire.requests(method)).toHaveLength(1);
});

test("a definitive refusal retries one free ID and a late reply does not claim focus", async () => {
  const stop = watchInput(window);
  try {
    let resolve!: (value: unknown) => void;
    wire.handlers[method] = () => {
      if (wire.requests(method).length === 1)
        throw new RpcError("notes.id_taken", { path: "taken.md", free: "점검-2" });
      return new Promise((done) => {
        resolve = done;
      });
    };
    fireEvent.click(await show());
    await waitFor(() => expect(wire.requests(method).map((p) => p.id)).toEqual(["점검", "점검-2"]));
    fireEvent.keyDown(screen.getByRole("textbox"), { key: "a" });
    await act(async () => resolve({ ...made, id: "점검-2" }));
    expect(added).toHaveBeenCalledOnce();
    expect(added.mock.calls[0]![2]()).toBe(false);
  } finally {
    stop();
  }
});
