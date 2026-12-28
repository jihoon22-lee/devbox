import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { watchInput } from "../../../workbench/input";
import * as open from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { noteTarget } from "../notePaths";
import { NotesWire } from "../test-wire";
import { CreateDatabase } from "./CreateDatabase";

const method = "notes.database_create";
const made = { path: "운영/점검.md", id: "ops" };
let wire: NotesWire;
const close = vi.fn();
beforeEach(() => {
  resetWorkbench();
  close.mockClear();
  wire = new NotesWire();
  wire.handlers[method] = () => made;
  wire.tree = [{ dir: true, path: "운영", title: "" }];
  vi.spyOn(open, "openTarget");
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});
async function show(insert?: (id: string) => boolean) {
  render(
    <RpcProvider client={wire.client}>
      {insert ? (
        <CreateDatabase name="점검" onClose={close} insert={insert} />
      ) : (
        <CreateDatabase folder="운영" onClose={close} />
      )}
    </RpcProvider>,
  );
  await screen.findByRole("dialog");
  const name = screen.getByRole("textbox", { name: "이름" });
  const id = screen.getByRole("textbox", { name: "ID" });
  const submit = screen.getByRole("button", { name: insert ? "넣기" : "만들기" });
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  return { name, id, submit };
}
const change = (node: HTMLElement, value: string) => fireEvent.change(node, { target: { value } });
test("the ID follows the name up to a manual edit and a taken ID is never replaced silently", async () => {
  wire.handlers[method] = () => {
    throw new RpcError("notes.id_taken", { path: "운영/점검.md", free: "ops-2" });
  };
  const { name, id, submit } = await show();
  change(name, "운영 점검");
  expect(id).toHaveValue("운영-점검");
  change(id, "_bad");
  change(name, "점검");
  fireEvent.click(submit);
  expect(wire.requests(method)).toHaveLength(0);
  change(id, "ops");
  fireEvent.click(submit);
  const use = await screen.findByRole("button", { name: "‘ops-2’ 쓰기" });
  expect(wire.requests(method)).toEqual([{ folder: "운영", id: "ops", name: "점검" }]);
  fireEvent.click(use);
  expect(id).toHaveValue("ops-2");
  expect(wire.requests(method)).toHaveLength(1);
  wire.handlers[method] = () => ({ ...made, id: "ops-2" });
  fireEvent.click(submit);
  await waitFor(() => expect(open.openTarget).toHaveBeenCalledWith(noteTarget(made.path), {}));
});
test.each(["made", "absent", "unknown"])("a lost creation reply checks the database ID, %s", async (outcome) => {
  wire.handlers[method] = () => {
    throw new RpcError("internal");
  };
  wire.handlers["notes.database_view"] = () => {
    if (outcome === "made") return { ...made, title: "점검", definition: { id: "ops" }, problem: null };
    throw new RpcError(outcome === "absent" ? "notes.not_found" : "internal");
  };
  const { name, id, submit } = await show();
  change(name, "점검");
  change(id, "ops");
  fireEvent.click(submit);
  if (outcome === "absent") {
    await screen.findByText("만들지 못했습니다.");
    expect(submit).toHaveAttribute("aria-disabled", "false");
  } else {
    if (outcome === "unknown") {
      const check = await screen.findByRole("button", { name: "다시 확인" });
      expect(submit).toHaveAttribute("aria-disabled", "true");
      wire.handlers["notes.database_view"] = () => ({
        ...made,
        title: "점검",
        definition: { id: "ops" },
        problem: null,
      });
      fireEvent.click(check);
    }
    await screen.findByText(/이 요청으로 만들었는지/);
    expect(close).not.toHaveBeenCalled();
  }
  expect(wire.requests(method)).toHaveLength(1);
  expect(wire.requests("notes.database_view")[0]).toMatchObject({ at: { by: "id", id: "ops" } });
});
test("leaving while creating opens the result behind", async () => {
  const stop = watchInput(window);
  try {
    let resolve!: (value: unknown) => void;
    wire.handlers[method] = () =>
      new Promise((done) => {
        resolve = done;
      });
    const { name, submit } = await show();
    change(name, "ops");
    fireEvent.click(submit);
    fireEvent.click(submit);
    const other = document.body.appendChild(document.createElement("textarea"));
    fireEvent.keyDown(other, { key: "a" });
    other.remove();
    await act(async () => resolve(made));
    expect(wire.requests(method)).toHaveLength(1);
    expect(open.openTarget).toHaveBeenCalledWith(noteTarget(made.path), { show: "behind" });
  } finally {
    stop();
  }
});
test("the slash checks availability and keeps the window if placement changed", async () => {
  const insert = vi.fn(() => false);
  const { submit, name } = await show(insert);
  expect(name).toHaveValue("점검");
  expect(screen.queryByRole("combobox")).toBeNull();
  wire.handlers["notes.database_view"] = () => {
    throw new RpcError("notes.not_found");
  };
  fireEvent.click(submit);
  await screen.findByText("그 자리에 넣을 수 없습니다. 창을 닫고 다시 해 주세요.");
  expect(insert).toHaveBeenCalledWith("점검");
  expect(wire.requests(method)).toHaveLength(0);
});

test("composition Enter does not submit or discard the name", async () => {
  const { name, submit } = await show();
  fireEvent.compositionStart(name);
  change(name, "점검");
  fireEvent.keyDown(name, { key: "Enter", isComposing: true, keyCode: 229 });
  fireEvent.submit(name.closest("form")!);
  expect(wire.requests(method)).toHaveLength(0);
  expect(close).not.toHaveBeenCalled();
  fireEvent.compositionEnd(name);
  fireEvent.click(submit);
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  expect(wire.requests(method)).toHaveLength(1);
});

test("a later refused ID never opens its owner after an earlier lost answer", async () => {
  wire.handlers[method] = () => {
    if (wire.requests(method).length === 1) throw new RpcError("internal");
    throw new RpcError("notes.id_taken", { path: "other.md", free: "other-2" });
  };
  wire.handlers["notes.database_view"] = ({ at }) => {
    if ((at as { id: string }).id === "ops") throw new RpcError("notes.not_found");
    return { path: "other.md", id: "other" };
  };
  const { name, id, submit } = await show();
  change(name, "점검");
  change(id, "ops");
  fireEvent.click(submit);
  await screen.findByText("만들지 못했습니다.");
  change(id, "other");
  fireEvent.click(submit);
  await screen.findByText(/이미 쓰는 ID입니다: other.md/);
  expect(open.openTarget).not.toHaveBeenCalled();
  expect(name).toHaveValue("점검");
  expect(id).toHaveValue("other");
  expect(wire.requests("notes.database_view")).toHaveLength(1);
});
test("a restarted daemon scans before showing a possible database", async () => {
  wire.handlers[method] = () => wire.close();
  wire.handlers["notes.database_view"] = () => {
    if (wire.requests("notes.database_view").length === 1) throw new RpcError("notes.scanning");
    return { ...made, title: "점검", definition: { id: "ops" }, problem: null };
  };
  const { name, id, submit } = await show();
  change(name, "점검");
  change(id, "ops");
  fireEvent.click(submit);
  await waitFor(() => expect(wire.client.state).not.toBe("ready"));
  expect(wire.requests("notes.database_view")).toHaveLength(0);
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("notes.database_view")).toHaveLength(1));
  fireEvent.click(submit);
  act(() => wire.emit("notes.changed", { rev: "2", paths: [], databases: true }));
  await screen.findByText(/이 요청으로 만들었는지/);
  expect(open.openTarget).not.toHaveBeenCalled();
  expect(wire.requests(method)).toHaveLength(1);
  expect(wire.requests("notes.database_view")).toEqual(
    [1, 2].map(() => ({ at: { by: "id", id: "ops" }, view: null, cursor: null })),
  );
});
test("the final slash checks an advancing suffix even when the ID already fills 64 characters", async () => {
  const base = "a".repeat(62),
    insert = vi.fn(() => true);
  const { id, submit } = await show(insert);
  change(id, base + "-2");
  wire.handlers["notes.database_view"] = ({ at }) => {
    const { id } = at as { id: string };
    if (id === base + "-4") throw new RpcError("notes.not_found");
    return { path: "other.md", id };
  };
  fireEvent.click(submit);
  fireEvent.click(await screen.findByRole("button", { name: "‘" + base + "-4’ 쓰기" }));
  fireEvent.click(submit);
  await waitFor(() => expect(insert).toHaveBeenCalledWith(base + "-4"));
  expect(wire.requests("notes.database_view").map((p) => p.at)).toEqual(
    [2, 3, 4, 4].map((n) => ({ by: "id", id: base + "-" + n })),
  );
});

test("the slash transfers focus once, after the dialog releases it", async () => {
  wire.handlers["notes.database_view"] = () => {
    throw new RpcError("notes.not_found");
  };
  const focus = vi.fn(() => {
    expect(document.querySelector("[data-dialog-content]")).toBeNull();
  });
  const view = render(
    <RpcProvider client={wire.client}>
      <CreateDatabase name="점검" insert={() => focus} onClose={close} />
    </RpcProvider>,
  );
  const submit = await screen.findByRole("button", { name: "넣기" });
  await waitFor(() => expect(submit).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(submit);
  await waitFor(() => expect(close).toHaveBeenCalledOnce());
  expect(focus).not.toHaveBeenCalled();
  view.unmount();
  await waitFor(() => expect(focus).toHaveBeenCalledOnce());
});

test.each([
  { path: "다른 곳/점검.md", title: "점검" },
  { path: made.path, title: "다른 제목" },
  { path: made.path, title: "점검", problem: { kind: "broken" } },
  { path: made.path, title: "점검" },
])("a lost refusal never opens an existing page $path $title", async (other) => {
  wire.handlers[method] = () => {
    throw new RpcError("internal");
  };
  wire.handlers["notes.database_view"] = () => ({ ...made, definition: { id: "ops" }, problem: null, ...other });
  const { name, id, submit } = await show();
  change(name, "점검");
  change(id, "ops");
  await act(async () => {
    fireEvent.click(submit);
  });
  expect(open.openTarget).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
  expect(name).toHaveValue("점검");
  expect(screen.getByRole("alert")).toHaveTextContent(other.path);
});

test("an unknown database creation is verified before offering any new write", async () => {
  const { name, id, submit } = await show();
  change(name, "점검");
  change(id, "ops");
  const call = vi.spyOn(wire.client, "call").mockRejectedValueOnce(new RpcError("result_unknown"));
  wire.handlers["notes.database_view"] = () => {
    throw new RpcError("internal");
  };
  fireEvent.click(submit);
  await screen.findByRole("button", { name: "다시 확인" });
  expect(submit).toHaveAttribute("aria-disabled", "true");
  expect(call.mock.calls.filter(([asked]) => asked === method)).toHaveLength(1);
  expect(wire.requests("notes.database_view")[0]).toMatchObject({ at: { by: "id", id: "ops" } });
});
