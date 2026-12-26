import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useToasts } from "../../../ui";
import { watchInput } from "../../../workbench/input";
import { databasePage, NotesWire } from "../test-wire";
import { DatabaseBlock } from "./DatabaseBlock";

let wire: NotesWire;
const method = "notes.row_create";
const made = { path: "점검.md", id: "점검" };
const answer = (title = "점검") => ({
  database: "ops",
  row: { path: made.path, id: made.id, title, rev: null, cells: {}, problem: null },
});
const fail = (code: ConstructorParameters<typeof RpcError>[0], detail?: unknown): never => {
  throw new RpcError(code, detail);
};
const taken = () => fail("notes.id_taken", { path: "운영/점검.md", free: "점검-2" });
const writes = () => wire.requests(method);
beforeEach(() => {
  wire = new NotesWire();
  wire.handlers["notes.database_view"] = () => {
    const data = databasePage("ops.md", "all");
    data.groups[0]!.rows = [{ path: made.path, id: made.id, title: "점검", rev: null, cells: {}, problem: null }];
    data.groups[0]!.count = data.total = data.count = 1;
    return data;
  };
  wire.handlers[method] = () => made;
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  useToasts.setState({ items: [] });
});
const openRow = vi.fn();
async function show(title = "점검") {
  render(
    <RpcProvider client={wire.client}>
      <DatabaseBlock path="ops.md" text={() => ""} onOpen={openRow} onSource={vi.fn()} />
    </RpcProvider>,
  );
  const trigger = await screen.findByRole("button", { name: "새 행" });
  await waitFor(() => expect(trigger).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(trigger);
  const dialog = within(await screen.findByRole("dialog", { name: "새 행" }));
  const input = dialog.getByRole("textbox", { name: "제목" });
  fireEvent.change(input, { target: { value: title } });
  const submit = dialog.getByRole("button", { name: "만들기" });
  await act(async () => {
    fireEvent.click(submit);
  });
  return { dialog, input, submit };
}
test("a lost reply and a restarted daemon still leave exactly one row after scanning", async () => {
  let files = 0,
    reads = 0;
  wire.handlers[method] = () => {
    files++;
    wire.close();
  };
  wire.handlers["notes.row"] = () => (++reads === 1 ? fail("notes.scanning") : answer());
  const { submit } = await show();
  await waitFor(() => expect(wire.client.state).not.toBe("ready"));
  expect(reads).toBe(0);
  await act(async () => wire.connect());
  await waitFor(() => expect(reads).toBe(1));
  expect(submit).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(submit);
  act(() => wire.emit("notes.changed", { rev: "2", paths: [], databases: true }));
  await screen.findByText(/이 요청으로 만들었는지/);
  expect(files).toBe(1);
  expect(writes()).toEqual([{ database: { id: "ops", fieldsRev: "a", path: "ops.md" }, title: "점검", id: "점검" }]);
  expect(wire.requests("notes.row")).toEqual([1, 2].map(() => ({ at: { by: "id", database: "ops", id: "점검" } })));
  expect(useToasts.getState().items).toHaveLength(0);
});
test("a definite id_taken retries once with the free ID and a fresh request ID", async () => {
  wire.handlers[method] = () => (writes().length === 1 ? taken() : { ...made, id: "점검-2" });
  await show();
  await waitFor(() => expect(writes().length).toBe(2));
  expect(writes().map((p) => p.id)).toEqual(["점검", "점검-2"]);
  const ids = wire.sent
    .filter((m) => m.method === method)
    .map((m) => (m as { clientRequestId?: string }).clientRequestId);
  expect(ids.every(Boolean)).toBe(true);
  expect(new Set(ids).size).toBe(2);
});
test.each(["점검", "다른 제목"])("after a lost reply a collision is checked by ID first, found %s", async (title) => {
  let reads = 0;
  wire.handlers[method] = () =>
    writes().length === 1 ? fail("internal") : writes().length === 2 ? taken() : { ...made, id: "점검-2" };
  wire.handlers["notes.row"] = () => (++reads === 1 ? fail("notes.not_found") : answer(title));
  const { dialog, submit } = await show();
  await dialog.findByText("만들지 못했습니다.");
  fireEvent.click(submit);
  await waitFor(() => expect(reads).toBe(2));
  expect(writes().map((p) => p.id)).toEqual(["점검", "점검"]);
  if (title === "다른 제목") {
    const accept = await dialog.findByRole("button", { name: "새 ID로 만들기" });
    expect(dialog.getByText(/이미 쓰는 ID입니다/)).toHaveTextContent("운영/점검.md");
    fireEvent.click(accept);
    await waitFor(() => expect(writes().at(-1)?.id).toBe("점검-2"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  } else await screen.findByText(/이 요청으로 만들었는지/);
});
test("an uncertain row can only be checked again", async () => {
  wire.handlers[method] = () => fail("internal");
  wire.handlers["notes.row"] = () => fail("internal");
  const { dialog, input, submit } = await show();
  await dialog.findByText("만들어졌는지 확인하지 못했습니다.");
  expect(input).toHaveValue("점검");
  fireEvent.click(submit);
  expect(writes()).toHaveLength(1);
  wire.handlers["notes.row"] = () => answer();
  fireEvent.click(dialog.getByRole("button", { name: "다시 확인" }));
  await screen.findByText(/이 요청으로 만들었는지/);
  expect(writes()).toHaveLength(1);
});
test("a filtered-out result is announced after refreshing the view", async () => {
  wire.handlers["notes.database_view"] = () => {
    const data = databasePage("ops.md", "empty");
    data.definition!.views[1]!.filters = [{ key: "status", op: "filled" }];
    return data;
  };
  await show();
  await waitFor(() =>
    expect(useToasts.getState().items.at(-1)?.title).toContain("이 보기의 필터에 맞지 않아 보이지 않습니다."),
  );
  expect(wire.requests("notes.database_view")).toHaveLength(2);
});

test("retrying after scanning reuses the ID but gives the mutation a new request ID", async () => {
  wire.handlers[method] = () => (writes().length === 1 ? fail("notes.scanning") : made);
  const { dialog, submit } = await show();
  await dialog.findByText(/노트를 아직 읽는 중/);
  fireEvent.click(submit);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(writes().map((p) => p.id)).toEqual(["점검", "점검"]);
  const ids = wire.sent
    .filter((m) => m.method === method)
    .map((m) => (m as { clientRequestId?: string }).clientRequestId);
  expect(ids.every(Boolean)).toBe(true);
  expect(new Set(ids).size).toBe(2);
});

test.each([false, true])("the refreshed title is picked only in the starting tab, moved %s", async (moved) => {
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(320);
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(600);
  const stop = watchInput(window);
  try {
    let resolve!: (value: unknown) => void;
    wire.handlers[method] = () =>
      new Promise((done) => {
        resolve = done;
      });
    wire.handlers["notes.database_view"] = () => {
      const data = databasePage("ops.md", "all");
      data.groups[0]!.rows = [{ ...answer("기존").row, id: "old", path: "old.md" }, answer().row];
      data.groups[0]!.count = data.total = data.count = 2;
      return data;
    };
    const { input } = await show();
    if (moved) fireEvent.keyDown(input, { key: "a" });
    await act(async () => resolve(made));
    await waitFor(() => expect(useToasts.getState().items.length).toBeGreaterThan(0));
    const selected = () => document.querySelector('[aria-selected="true"][role="gridcell"]');
    await waitFor(() => expect(selected()).toHaveTextContent(moved ? "기존" : "점검"));
    if (!moved) await waitFor(() => expect(selected()).toHaveFocus());
    expect(writes()).toHaveLength(1);
  } finally {
    stop();
  }
});

test("a stale revision and a missing page leave the same title for a reviewed retry", async () => {
  wire.handlers[method] = () =>
    writes().length === 1 ? fail("notes.state_changed", { what: "definition", current: null }) : made;
  const { dialog, submit, input } = await show();
  await dialog.findByText(/새 정의를 확인한 뒤/);
  wire.handlers["notes.database_view"] = () => fail("notes.not_found");
  fireEvent.click(dialog.getByRole("button", { name: "새 정의 확인" }));
  await waitFor(() => expect(wire.requests("notes.database_view")).toHaveLength(2));
  await waitFor(() =>
    expect(dialog.getByRole("button", { name: "새 정의 확인" })).toHaveAttribute("aria-disabled", "false"),
  );
  expect(input).toHaveValue("점검");
  wire.handlers["notes.database_view"] = () => {
    const data = databasePage("ops.md", "all");
    data.definition!.fieldsRev = "b";
    return data;
  };
  fireEvent.click(dialog.getByRole("button", { name: "새 정의 확인" }));
  await waitFor(() => expect(submit).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(submit);
  await waitFor(() => expect(writes()).toHaveLength(2));
  expect(writes().map((p) => p.database)).toEqual(
    ["a", "b"].map((fieldsRev) => ({ path: "ops.md", id: "ops", fieldsRev })),
  );
  expect(writes()[1]?.title).toBe("점검");
});
test("a lost automatic retry names the owner of the second ID", async () => {
  wire.handlers[method] = () => (writes().length === 1 ? taken() : fail("internal"));
  wire.handlers["notes.row"] = () => ({
    database: "ops",
    row: { ...answer("다른 제목").row, path: "b.md", id: "점검-2" },
  });
  const { dialog } = await show();
  expect(await dialog.findByText(/이미 쓰는 ID입니다/)).toHaveTextContent("b.md");
  expect(writes()).toHaveLength(2);
});
test("a conclusive filter miss is announced even when another pane has focus", async () => {
  const stop = watchInput(window);
  try {
    let resolve!: (value: unknown) => void;
    wire.handlers[method] = () =>
      new Promise((done) => {
        resolve = done;
      });
    wire.handlers["notes.database_view"] = () => {
      const data = databasePage("ops.md", "empty");
      data.definition!.views[1]!.filters = [{ key: "status", op: "filled" }];
      return data;
    };
    const { input } = await show();
    fireEvent.keyDown(input, { key: "a" });
    await act(async () => resolve(made));
    await waitFor(() =>
      expect(useToasts.getState().items.at(-1)?.title).toContain("이 보기의 필터에 맞지 않아 보이지 않습니다."),
    );
  } finally {
    stop();
  }
});

test("a creation notice opens in the same window as a title", async () => {
  await show();
  await waitFor(() => expect(useToasts.getState().items.at(-1)?.action).toBeDefined());
  useToasts.getState().items.at(-1)?.action?.run();
  expect(openRow).toHaveBeenCalledWith(made.path);
});

test("a changed title never inherits the check for an earlier lost answer", async () => {
  wire.handlers[method] = () =>
    writes().length === 1 ? fail("internal") : fail("notes.id_taken", { path: "기존.md", free: "기존-2" });
  wire.handlers["notes.row"] = () =>
    writes().length === 1
      ? fail("notes.not_found")
      : { database: "ops", row: { ...answer("기존").row, id: "기존", path: "기존.md" } };
  const { input, submit } = await show();
  await screen.findByText("만들지 못했습니다.");
  fireEvent.change(input, { target: { value: "기존" } });
  await act(async () => {
    fireEvent.click(submit);
  });
  expect(screen.getByRole("dialog")).toBeVisible();
  expect(useToasts.getState().items).toHaveLength(0);
  expect(wire.requests("notes.row")).toHaveLength(1);
});

test.each(["점검", "점검-2"])("normalizing the title keeps the lost request for %s", async (id) => {
  const files = new Set<string>();
  wire.handlers[method] = (request) => {
    if (request.id === "점검" && id !== "점검") return taken();
    if (files.has(String(request.id))) return fail("notes.id_taken", { path: made.path, free: "점검-3" });
    files.add(String(request.id));
    return fail("internal");
  };
  wire.handlers["notes.row"] = () => ({ ...answer(), row: { ...answer().row, id } });
  const { input, submit } = await show("점검 ");
  await screen.findByText(/이 요청으로 만들었는지/);
  fireEvent.change(input, { target: { value: "점" } });
  fireEvent.change(input, { target: { value: "점검" } });
  await act(async () => {
    fireEvent.click(submit);
  });
  expect([...files]).toEqual([id]);
  expect(
    writes()
      .slice(-2)
      .map((p) => p.id),
  ).toEqual([id, id]);
});
