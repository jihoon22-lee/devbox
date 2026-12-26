import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { watchInput } from "../../../workbench/input";
import { databasePage, NotesWire } from "../test-wire";
import { AttachNote } from "./AttachNote";
import { DatabaseBlock } from "./DatabaseBlock";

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
  wire.docs.write({ root: "vault", path: "old.md" }, "original");
  const preview = wire.handlers["notes.row_preview"]!;
  wire.handlers["notes.row_preview"] = async (params) => ({ ...((await preview(params)) as object), title: "점검" });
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
async function show(total = 1, multi = false, delayed = false) {
  render(
    <RpcProvider client={wire.client}>
      <AttachNote
        database={database}
        total={total}
        onClose={() => {}}
        onMade={added}
        fields={[
          {
            key: "status",
            name: "상태",
            type: multi ? "multi" : "status",
            options: [{ value: "doing", name: "진행 중" }],
          },
        ]}
        groups={[
          {
            count: 1,
            more: false,
            option: null,
            rows: [{ id: "b", path: "other.md", title: "기존", problem: null, rev: null, cells: {} }],
          },
        ]}
      />
    </RpcProvider>,
  );
  fireEvent.change(await screen.findByRole("textbox", { name: "노트 찾기" }), { target: { value: "점검" } });
  const old = await screen.findByRole("button", { name: /old.md/ });
  if (total === 1) await waitFor(() => expect(old).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(old);
  const add = screen.getByRole("button", { name: "추가" });
  if (!delayed && total === 1) await waitFor(() => expect(add).toHaveAttribute("aria-disabled", "false"));
  return add;
}
test("templates and known rows are locked and an empty note is attached once", async () => {
  const add = await show();
  for (const name of [/템플릿은 행이 될 수 없습니다/, /이미 행입니다/])
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(add);
  await waitFor(() => expect(added).toHaveBeenCalledOnce());
  expect(wire.requests(method)).toEqual([{ database, ...made, rev: expect.any(String), seen: [] }]);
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

test("a restarted daemon scans before confirming a single attachment by path", async () => {
  wire.handlers[method] = () => wire.close();
  wire.handlers["notes.row"] = () => {
    if (wire.requests("notes.row").length === 1) throw new RpcError("notes.scanning");
    return { database: "ops", row: made };
  };
  const button = await show();
  fireEvent.click(button);
  await waitFor(() => expect(wire.client.state).not.toBe("ready"));
  expect(wire.requests("notes.row")).toHaveLength(0);
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("notes.row")).toHaveLength(1));
  fireEvent.click(button);
  act(() => wire.emit("notes.changed", { rev: "2", paths: [], databases: true }));
  await waitFor(() => expect(added).toHaveBeenCalledOnce());
  expect(wire.requests(method)).toHaveLength(1);
  expect(wire.requests("notes.row")).toEqual([1, 2].map(() => ({ at: { by: "path", path: made.path } })));
});
test("every snapshot moves focus to review and rejects a repeated Enter and second click", async () => {
  wire.handlers[method] = () => {
    const count = wire.requests(method).length;
    if (count <= 2) throw new RpcError("notes.row_has_values", { values: [count === 1 ? first : second] });
    return made;
  };
  let submit = await show();
  for (const n of [1, 2]) {
    submit.focus();
    fireEvent.click(submit, { detail: 1 });
    const review = await screen.findByText(n === 1 ? /상태 · doing/ : /확인 필요/);
    const next = screen.getByRole("button", { name: "그대로 추가" });
    expect.soft(review.closest("[tabindex]")).toHaveFocus();
    expect.soft(next).not.toBe(submit);
    fireEvent.keyDown(next, { key: "Enter", repeat: true });
    fireEvent.click(next, { detail: 2 });
    await act(async () => {});
    expect(wire.requests(method)).toHaveLength(n);
    submit = next;
  }
  fireEvent.click(submit, { detail: 1 });
  await waitFor(() => expect(added).toHaveBeenCalledOnce());
  expect(wire.requests(method).map((p) => p.seen)).toEqual([[], [first], [second]]);
});

function showDatabase() {
  render(
    <RpcProvider client={wire.client}>
      <DatabaseBlock path="ops.md" text={() => ""} onOpen={vi.fn()} onSource={vi.fn()} />
    </RpcProvider>,
  );
}
async function press(name: string | RegExp) {
  const button = await screen.findByRole("button", { name });
  await waitFor(() => expect(button).toHaveAttribute("aria-disabled", "false"));
  await act(async () => {
    fireEvent.click(button);
  });
}
async function chooseNote() {
  await press("기존 노트 추가…");
  const query = await screen.findByRole("textbox", { name: "노트 찾기" });
  fireEvent.change(query, { target: { value: "점검" } });
  await press(/old.md/);
  return query;
}

test("row dialogs wait for the saved field while the refreshed view is in flight", async () => {
  const page = databasePage("ops.md", "empty");
  const definition = {
    ...page.definition!,
    rev: "b",
    fieldsRev: "b",
    fields: [{ key: "due", name: "기한", type: "text" }],
  };
  wire.handlers["notes.database_view"] = () => page;
  wire.handlers["notes.database_update"] = () => ({ definition });
  showDatabase();
  fireEvent.click(await screen.findByRole("button", { name: "속성…" }));
  fireEvent.click(screen.getByRole("button", { name: "속성 추가" }));
  fireEvent.change(screen.getByLabelText("이름"), { target: { value: "기한" } });
  fireEvent.change(screen.getByLabelText("키"), { target: { value: "due" } });
  let release!: () => void;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  wire.handlers["notes.database_view"] = async () => {
    await held;
    return { ...page, definition };
  };
  fireEvent.click(screen.getByRole("button", { name: "적용" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  act(() => wire.emit("notes.changed", { rev: "2", paths: ["ops.md"], databases: true }));
  for (const name of ["기존 노트 추가…", "새 행"]) {
    const button = screen.getByRole("button", { name });
    expect(button).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(button);
    expect(screen.queryByRole("dialog")).toBeNull();
  }
  await act(async () => release());
  await chooseNote();
  const saved = { ...database, fieldsRev: "b" };
  expect(wire.requests("notes.row_preview")).toEqual([{ path: made.path, database: saved }]);
  await press("추가");
  await waitFor(() => expect(wire.requests(method)).toEqual([expect.objectContaining({ database: saved })]));
});

test("a foreign change before preview blocks attachment until explicit review, even across reconnect", async () => {
  const page = databasePage("ops.md", "empty");
  wire.handlers["notes.database_view"] = () => page;
  const preview = wire.handlers["notes.row_preview"]!;
  wire.handlers["notes.row_preview"] = (params) => {
    if ((params.database as typeof database | null)?.fieldsRev === "a")
      throw new RpcError("notes.state_changed", { what: "definition", current: null });
    return preview(params);
  };
  showDatabase();
  await chooseNote();
  const review = await screen.findByRole("button", { name: "새 정의 확인" });
  expect(review).toHaveAttribute("aria-disabled", "false");
  act(() => wire.close());
  expect(review).toHaveAttribute("aria-disabled", "true");
  page.definition!.fieldsRev = "b";
  await act(async () => wire.connect());
  await waitFor(() => expect(review).toHaveAttribute("aria-disabled", "false"));
  const add = screen.getByRole("button", { name: "추가" });
  expect(add).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(add);
  expect(wire.requests(method)).toHaveLength(0);
  fireEvent.click(review);
  await press("추가");
  await waitFor(() => expect(wire.requests(method)).toHaveLength(1));
  expect(wire.requests(method)[0]?.database).toEqual({ ...database, fieldsRev: "b" });
});

test("reviewing a new definition retains the search but clears old attachment consent", async () => {
  let rev = "a";
  wire.handlers["notes.database_view"] = () => {
    const data = databasePage("ops.md", "all");
    data.definition!.fieldsRev = rev;
    data.definition!.fields = [
      {
        key: "status",
        type: "status",
        name: rev === "a" ? "상태" : "새 상태",
        options: [{ name: "진행 중", value: "doing" }],
      },
    ];
    return data;
  };
  wire.handlers[method] = () => {
    const count = wire.requests(method).length;
    if (count === 2) throw new RpcError("notes.state_changed", { what: "definition", current: null });
    if (count < 4) throw new RpcError("notes.row_has_values", { values: [first] });
    return made;
  };
  showDatabase();
  const query = await chooseNote();
  await press("추가");
  await press("그대로 추가");
  await screen.findByText(/새 정의를 확인한 뒤/);
  rev = "b";
  await press("새 정의 확인");
  await waitFor(() => expect(screen.queryByText(/상태 · doing/)).toBeNull());
  expect(query).toHaveValue("점검");
  await press("추가");
  await screen.findByText(/새 상태 · doing/);
  await press("그대로 추가");
  await waitFor(() => expect(wire.requests(method)).toHaveLength(4));
  expect(wire.requests(method).map((p) => p.seen)).toEqual([[], [first], [], [first]]);
  expect(wire.requests(method).map((p) => (p.database as { fieldsRev: string }).fieldsRev)).toEqual([
    "a",
    "a",
    "b",
    "b",
  ]);
});
test("a valid multi value displays each name once before the length limit", async () => {
  const value = Array(600).fill("doing");
  wire.handlers[method] = () => {
    throw new RpcError("notes.row_has_values", { values: [{ key: "status", raw: "[doing, …]", value }] });
  };
  fireEvent.click(await show(1, true));
  const label = await screen.findByText(/상태 · \[doing/);
  expect(label.textContent).toBe("상태 · [doing, …] · 진행 중");
});

test.each(["pick", "values", "daemon"])(
  "replacing the selected file after %s requires a fresh choice",
  async (stage) => {
    wire.handlers[method] = () => {
      if (stage === "daemon") throw new RpcError("notes.state_changed", { what: "row" });
      if (stage === "values" && wire.requests(method).length === 1)
        throw new RpcError("notes.row_has_values", { values: [first] });
      return made;
    };
    let submit = await show();
    if (stage === "values") {
      fireEvent.click(submit);
      submit = await screen.findByRole("button", { name: "그대로 추가" });
    }
    if (stage !== "daemon") wire.docs.write({ root: "vault", path: "old.md" }, "other");
    await act(async () => {
      fireEvent.click(submit);
    });
    expect(added).not.toHaveBeenCalled();
    expect(wire.requests(method)).toHaveLength(stage === "pick" ? 0 : 1);
    expect(screen.getByRole("button", { name: "추가" })).toHaveAttribute("aria-disabled", "true");
    expect(screen.queryByRole("group", { name: "이미 있는 값" })).toBeNull();
    expect(screen.getByRole("alert")).toHaveTextContent("다시 골라");
  },
);
test.each(["wrong", "duplicate", "right"])(
  "a lost attachment after a suffix checks the exact unique ID: %s",
  async (kind) => {
    wire.handlers[method] = () => {
      if (wire.requests(method).length === 1)
        throw new RpcError("notes.id_taken", { path: "taken.md", free: "점검-2" });
      throw new RpcError("internal");
    };
    wire.handlers["notes.row"] = () => ({
      database: "ops",
      row: {
        ...made,
        id: kind === "wrong" ? "점검" : "점검-2",
        problem: kind === "duplicate" ? { kind: "same_id", paths: ["old.md", "other.md"] } : null,
      },
    });
    const add = await show();
    await act(async () => {
      fireEvent.click(add);
    });
    expect(wire.requests(method).map((p) => p.id)).toEqual(["점검", "점검-2"]);
    if (kind === "right") expect(added).toHaveBeenCalledOnce();
    else {
      expect(added).not.toHaveBeenCalled();
      expect(screen.getByRole("button", { name: "다시 확인" })).toBeVisible();
    }
  },
);

test("changing the file while the first ID refusal is delayed revokes consent to the free ID", async () => {
  let refuse!: () => void;
  wire.handlers[method] = () =>
    new Promise((_, reject) => {
      refuse = () => reject(new RpcError("notes.id_taken", { path: "busy.md", free: "점검-2" }));
    });
  const add = await show();
  fireEvent.click(add);
  await waitFor(() => expect(refuse).toBeDefined());
  wire.docs.write({ root: "vault", path: "old.md" }, "replacement");
  await act(async () => refuse());
  expect(wire.requests(method)).toHaveLength(1);
  expect(await screen.findByRole("alert")).toHaveTextContent("다시 골라");
  wire.handlers[method] = () => made;
  await waitFor(() => expect(screen.getByRole("button", { name: /old.md/ })).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(screen.getByRole("button", { name: /old.md/ }));
  await waitFor(() => expect(add).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(add);
  await waitFor(() => expect(added).toHaveBeenCalledOnce());
  const [first, second] = wire.requests(method);
  expect(first?.rev).not.toBe(second?.rev);
  expect(second?.seen).toEqual([]);
});

test.each([false, true])(
  "a delayed first read requires new consent with a stale hit, fields present %s",
  async (hasValues) => {
    const values = hasValues ? [first] : [];
    let release!: () => void;
    const held = new Promise<void>((resolve) => {
      release = resolve;
    });
    wire.handlers["notes.row_preview"] = async () => {
      await held;
      return { path: made.path, title: "점검", rev: "replacement", values };
    };
    const submit = await show(1, false, true);
    expect(submit).toHaveAttribute("aria-disabled", "true");
    wire.handlers["search.notes"] = () => new Promise(() => {});
    act(() => wire.emit("search.changed", { rev: "2" }));
    wire.docs.write({ root: "vault", path: "old.md" }, "replacement");
    fireEvent.click(submit);
    await act(async () => release());
    expect(wire.requests(method)).toHaveLength(0);
    expect(screen.getByText(/점검 · old.md · replacement/)).toBeVisible();
    expect(wire.requests("notes.row_preview")).toEqual([{ path: made.path, database }]);
    if (hasValues) expect(screen.getByText(/상태 · doing/)).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: hasValues ? "그대로 추가" : "추가" }));
    await waitFor(() =>
      expect(wire.requests(method)).toEqual([{ ...made, database, rev: "replacement", seen: values }]),
    );
  },
);

test("a preview from a different unsaved draft cannot authorize an attachment", async () => {
  wire.handlers["notes.row_preview"] = () => {
    throw new RpcError("notes.open_unsaved");
  };
  const add = await show(1, false, true);
  expect(await screen.findByRole("alert")).toHaveTextContent("저장한 뒤 다시");
  expect(add).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(add);
  expect(wire.requests(method)).toHaveLength(0);
});
