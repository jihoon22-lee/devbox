import { undo } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../../rpc/client";
import type { RowOfNote } from "../../../rpc/gen/rpc";
import { useTopicInvalidation } from "../../../rpc/query";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { keyId, memoryJournal } from "../../documents/offlineJournal";
import { useDocuments } from "../../documents/store";
import { revOf } from "../../documents/test-daemon";
import { placed } from "../editor/touch";
import { insertRelated } from "../linkRelated";
import { NoteView } from "../NoteView";
import { noteKey } from "../notePaths";
import { useNoteViews } from "../noteViews";
import { NotesSession } from "../session";
import { NotesWire } from "../test-wire";
import { RowPanel } from "./RowPanel";
import { useRowChanges } from "./rowChanges";
import { useRow } from "./useRow";
// Load the real editor with the suite. The row checks wait for editability
// without counting the first transformation of the editor modules in Vite.
import "../NoteBody";

vi.hoisted(() => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
});
Object.defineProperties(Range.prototype, {
  getClientRects: { configurable: true, value: () => [] },
  getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
});
const path = "check.md";
const key = noteKey(path);
const prefix = "---\ndevbox-row: ops/a\nstate: doing\ntags: 운영\n---\n";
const note = prefix + "본문";
let wire: NotesWire;
let answer: RowOfNote;
const opened = vi.fn();
const docs = () => useDocuments.getState();
const disk = () => wire.docs.files.get(keyId(key))!.text!;
const editor = () => EditorView.findFromDOM(screen.getByRole("textbox", { name: "노트 편집기", hidden: true }))!;
const panel = () => screen.queryByRole("region", { name: "행 속성" });
const mode = (name: string) =>
  fireEvent.click(within(screen.getByLabelText("노트 보기")).getByRole("button", { name }));
beforeEach(() => {
  localStorage.clear();
  useNoteViews.setState({ modes: {}, failed: {}, last: "edit", wide: false });
  wire = new NotesWire();
  answer = {
    rev: "1",
    database: "ops",
    page: { path: "ops.md", title: "운영 점검" },
    problem: null,
    definition: {
      id: "ops",
      rev: "a",
      fieldsRev: "b",
      views: [],
      fields: [
        {
          key: "state",
          name: "상태",
          type: "status",
          options: [
            { value: "doing", name: "진행 중" },
            { value: "done", name: "완료" },
          ],
        },
        { key: "due", name: "기한", type: "date" },
      ],
    },
    row: {
      path,
      id: "a",
      title: "점검",
      problem: null,
      rev: null,
      cells: { state: { value: "doing", issue: null }, due: { value: "2026-12-30", issue: null } },
    },
  };
  wire.handlers["notes.row"] = () => answer;
  wire.handlers["notes.render"] = () => ({ html: "<p>본문</p>", mermaid: [] });
});
afterEach(() => {
  cleanup();
  opened.mockClear();
  useRowChanges.setState({ changes: {}, confirmed: {} });
});
async function open(text = note) {
  wire.docs.write(key, text);
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={memoryJournal()} windowId="main" />
        <NoteView path={path} onOpen={opened} />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(editor().state.readOnly).toBe(false));
}
const ready = () => screen.findByRole("region", { name: "행 속성" });
function type(text: string) {
  const view = editor();
  const from = view.state.doc.length;
  act(() =>
    view.dispatch({
      changes: { from, insert: text },
      selection: { anchor: from + text.length },
      userEvent: "input.type",
    }),
  );
}
test("a fresh empty row gets its sub-page link outside the protected properties", async () => {
  wire.handlers["notes.create"] = () => ({ path: "check/새.md", rev: null });
  const header = "---\ndevbox-row: ops/a\n---\n";
  await open(header);
  await ready();
  expect(editor().state.field(placed)).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "하위 페이지 추가" }));
  const dialog = within(screen.getByRole("dialog", { name: "하위 페이지 추가" }));
  fireEvent.change(dialog.getByRole("textbox", { name: "제목" }), { target: { value: "새" } });
  fireEvent.click(dialog.getByRole("button", { name: "만들기" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(wire.requests("notes.create")).toHaveLength(1);
  expect(docs().find(key)?.text).toBe(header + "[새](check/새.md)");
  act(() => void undo(editor()));
  expect(editor().state.doc.toString()).toBe(header);
});

test("a fresh empty row gets a related link as one undoable body edit", async () => {
  await open(prefix);
  await ready();
  expect(editor().state.field(placed)).toBe(false);
  act(() => {
    const related = { link: { kind: "project", id: "p1" } as const, name: "작업", detail: "" };
    expect(insertRelated(docs().find(key)!.id, related)).toBeUndefined();
  });
  expect(docs().find(key)?.text).toBe(prefix + "[작업](devbox:project/p1)");
  act(() => void undo(editor()));
  expect(editor().state.doc.toString()).toBe(prefix);
});

test.each([false, true])(
  "an edit and a value change both reach disk without a conflict, body first %s",
  async (bodyFirst) => {
    let seen = "";
    wire.handlers["notes.row_update"] = () => {
      seen = disk();
      wire.docs.write(key, seen.replace("state: doing", "state: done"));
      answer.row!.cells.state = { value: "done", issue: null };
      return { path, row: "a", value: "done", left: null };
    };
    await open();
    const panel = await ready();
    if (bodyFirst) type("가");
    fireEvent.click(within(panel).getByRole("button", { name: /상태.*진행 중/ }));
    fireEvent.click(await screen.findByRole("option", { name: /완료/ }));
    await waitFor(() => expect(wire.requests("notes.row_update")).toHaveLength(1));
    await act(async () => docs().settled());
    expect(seen).toBe(note + (bodyFirst ? "가" : ""));
    expect(wire.requests("notes.row_update")[0]).toMatchObject({
      path,
      row: "a",
      database: { id: "ops", fieldsRev: "b" },
      change: { kind: "set", key: "state", was: "doing", value: "done" },
    });
    await waitFor(() => expect(editor().state.doc.toString()).toContain("state: done"));
    type("나");
    await act(async () => {
      docs().save(key);
      await docs().settled();
    });
    expect(docs().find(key)?.state).toBe("Clean");
    expect(disk()).toBe(seen.replace("state: doing", "state: done") + "나");
    act(() => {
      while (undo(editor())) {}
    });
    expect(editor().state.doc.toString()).toBe(note.replace("state: doing", "state: done"));
  },
);
test("all defined fields, even hidden ones, use daemon values and body typing never asks again", async () => {
  await open();
  const region = await ready();
  const before = wire.requests("notes.row").length;
  type("가");
  type("나");
  await act(async () => {
    docs().save(key);
    await docs().settled();
  });
  expect(wire.requests("notes.row")).toHaveLength(before);
  fireEvent.click(within(region).getByText("운영 점검의 행"));
  expect(opened).toHaveBeenCalledWith("ops.md");
  expect(region).toHaveTextContent("2026-12-30");
  expect(region).toHaveTextContent("그 밖의 속성 tags 운영");
  expect(editor().dom.querySelector(".cm-note-properties")).toBeNull();
  fireEvent.click(within(region).getByRole("button", { name: "행 속성" }));
  expect(region).toHaveTextContent("행 속성 · 상태 진행 중 · 기한 2026-12-30");
  fireEvent.click(within(region).getByRole("button", { name: /행 속성/ }));
  mode("읽기");
  await screen.findByRole("region", { name: "읽기" });
  expect(panel()).toBeInTheDocument();
  fireEvent.click(within(region).getByText(/그 밖의 속성/));
  await waitFor(() => expect(panel()).toBeNull());
  expect(editor().contentDOM).toHaveTextContent("devbox-row");
});
test.each(["ordinary", "template", "invalid", "scanning", "failed"])(
  "the usual properties remain for %s",
  async (kind) => {
    if (kind === "template" || kind === "invalid") answer.row = null;
    if (kind === "scanning" || kind === "failed")
      wire.handlers["notes.row"] = () => {
        throw new RpcError(kind === "scanning" ? "notes.scanning" : "internal");
      };
    await open(kind === "ordinary" ? note.replace("devbox-row", "memo") : note);
    await waitFor(() => expect(editor().dom.querySelector(".cm-note-properties")).not.toBeNull());
    expect(wire.requests("notes.row")).toHaveLength(kind === "ordinary" ? 0 : 1);
    expect(panel()).toBeNull();
  },
);
test("a missing page and a broken definition explain how to see the values", async () => {
  answer.page = null;
  answer.definition = null;
  await open();
  expect(await ready()).toHaveTextContent(
    "데이터베이스 ‘ops’의 페이지를 찾지 못했습니다. 값은 원문에서 볼 수 있습니다.",
  );
  answer.page = { path: "ops.md", title: "운영 점검" };
  answer.problem = { kind: "bad_json", paths: [] };
  act(() => wire.emit("notes.changed", { rev: "2", paths: [], databases: true }));
  await screen.findByText("운영 점검의 행");
  expect(panel()).toHaveTextContent("데이터베이스를 그리지 못했습니다.");
});
test("a saved source property refreshes the row, body history leaves that write alone", async () => {
  await open();
  await ready();
  mode("원문");
  await waitFor(() => expect(panel()).toBeNull());
  const current = editor();
  const at = current.state.doc.toString().indexOf("doing");
  act(() => current.dispatch({ changes: { from: at, to: at + 5, insert: "done" }, userEvent: "input.type" }));
  answer.row!.cells.state = { value: "done", issue: null };
  await act(async () => {
    docs().save(key);
    await docs().settled();
  });
  mode("편집");
  await screen.findByRole("button", { name: /상태.*완료/ });
  expect(wire.requests("notes.row_update")).toHaveLength(0);
});

test("a refused typed value stays available with the current value", async () => {
  answer.definition!.fields.push({ key: "memo", name: "메모", type: "text" });
  wire.handlers["notes.row_update"] = () => {
    throw new RpcError("notes.state_changed", { what: "value", current: "외부" });
  };
  await open();
  const region = await ready();
  fireEvent.click(within(region).getByRole("button", { name: /메모/ }));
  const box = within(region).getByRole("textbox", { name: "메모" });
  fireEvent.input(box, { target: { value: "입력" } });
  fireEvent.keyDown(box, { key: "Enter" });
  await within(region).findByText(/외부/);
  expect(within(region).getByRole("button", { name: /입력/ })).toBeVisible();
  expect(wire.requests("notes.row_update")).toHaveLength(1);
});

test("a repeated ID offers a fresh ID, keeps editing off and opens source", async () => {
  answer.row!.problem = { kind: "same_id", paths: [path, "other.md"] };
  await open();
  const region = await ready();
  expect(region).toHaveTextContent("other.md");
  expect(within(region).getByRole("button", { name: "새 행으로 만들기" })).toBeVisible();
  expect(within(region).queryByRole("button", { name: /상태/ })).toBeNull();
  fireEvent.click(within(region).getByText("원문에서 열기"));
  await waitFor(() => expect(panel()).toBeNull());
  expect(wire.requests("notes.row_update")).toHaveLength(0);
});

const writes = () => wire.requests("notes.row_update");
const changes = () => Object.values(useRowChanges.getState().changes);
function multi(value: string[], unknown = false) {
  const field = answer.definition!.fields[0]!;
  field.type = "multi";
  answer.row!.cells.state = {
    value,
    issue: unknown ? { kind: "unknown", items: ["완료", "다른 값"], suggest: "done" } : null,
  };
}
test("a suggestion replaces only its matching unknown and retains the other file values", async () => {
  const was = ["doing", "완료", "다른 값", "done"];
  multi(was, true);
  const before = note.replace("state: doing", "state: [doing, 완료, 다른 값, done]");
  wire.handlers["notes.row_update"] = ({ change }) => {
    const { value } = change as { value: string[] };
    wire.docs.write(key, before.replace(/state: .*/, "state: [" + value.join(", ") + "]"));
    return { path, row: "a", value, left: null };
  };
  await open(before);
  fireEvent.click(within(await ready()).getByRole("button", { name: /상태.*확인 필요/ }));
  fireEvent.click(await screen.findByRole("button", { name: /완료.*으로 고치기/ }));
  await waitFor(() => expect(writes()).toHaveLength(1));
  expect(writes()[0]!.change).toEqual({ kind: "set", key: "state", was, value: ["doing", "done", "다른 값"] });
  expect(disk()).toBe(before.replace("state: [doing, 완료, 다른 값, done]", "state: [doing, done, 다른 값]"));
});

test.each(["메모", "숫자"])(
  "a disconnected %s draft is available in the reopened row without automatic retry",
  async (name) => {
    answer.definition!.fields.push({ key: "draft", name, type: name === "메모" ? "text" : "number" });
    const typed = " 한글  ";
    await open();
    const region = await ready();
    fireEvent.click(within(region).getByRole("button", { name: new RegExp(name) }));
    fireEvent.input(within(region).getByRole("textbox", { name }), { target: { value: typed } });
    act(() => wire.close());
    await waitFor(() =>
      expect(changes()[0]).toMatchObject({
        path,
        row: "a",
        was: null,
        database: { id: "ops", fieldsRev: "b" },
        field: { key: "draft" },
        ...(name === "메모" ? { value: typed } : { state: "invalid", typed }),
      }),
    );
    cleanup();
    await open();
    expect(await ready()).toHaveTextContent("한글");
    expect(writes()).toHaveLength(0);
  },
);
test("the shared editor keeps composition keys and Tab moves from the list to the next property", async () => {
  multi(["doing", "done"]);
  await open();
  const region = await ready();
  fireEvent.click(within(region).getByRole("button", { name: /상태/ }));
  const list = await screen.findByRole("listbox");
  const first = within(list).getAllByRole("option")[0]!;
  fireEvent.click(first);
  fireEvent.click(first);
  fireEvent.keyDown(list, { key: "Tab" });
  expect(within(region).getByRole("button", { name: /기한/ })).toHaveFocus();
  expect(writes()).toHaveLength(0);
  fireEvent.click(within(region).getByRole("button", { name: /기한/ }));
  const input = within(region).getByRole("textbox", { name: "기한" });
  fireEvent.compositionStart(input);
  fireEvent.keyDown(input, { key: "Enter", code: "Enter", isComposing: true });
  fireEvent.compositionEnd(input);
  expect(fireEvent.keyDown(input, { key: "Enter", code: "Enter", repeat: true })).toBe(false);
  expect(input).toHaveFocus();
  fireEvent.keyUp(input, { key: "Enter", code: "Enter" });
  fireEvent.keyDown(input, { key: "Tab", shiftKey: true });
  expect(within(region).getByRole("button", { name: /상태/ })).toHaveFocus();
  expect(writes()).toHaveLength(0);
});

test("a duplicate ID repair stays queued through collapse and an unrelated replacement never proves it", async () => {
  answer.row!.problem = { kind: "same_id", paths: [path, "other.md"] };
  let lose!: () => void;
  wire.handlers["notes.row_update"] = () =>
    new Promise((_, reject) => {
      lose = () => reject(new RpcError("internal"));
    });
  await open();
  const region = await ready();
  const repair = () => within(region).getByRole("button", { name: "새 행으로 만들기" });
  fireEvent.click(repair());
  fireEvent.click(repair());
  await waitFor(() => expect(writes()).toHaveLength(1));
  const fold = () => fireEvent.click(within(region).getByRole("button", { name: /행 속성/ }));
  fold();
  fold();
  expect(changes()[0]).toMatchObject({ path, row: "a", newId: true, state: "sending" });
  expect(repair()).toHaveAttribute("aria-disabled", "true");
  const replacement = { ...answer, row: { ...answer.row!, problem: null, id: "unrelated" } };
  wire.handlers["notes.row"] = () => replacement;
  act(() => lose());
  const check = await within(region).findByRole("button", { name: "다시 확인" });
  fireEvent.click(check);
  await waitFor(() => expect(changes()[0]?.state).toBe("unsure"));
  expect(writes()).toHaveLength(1);
  expect(wire.requests("notes.row").length).toBeGreaterThanOrEqual(3);
});

test("an escaped row key is read and hidden", async () => {
  await open(note.replace("devbox-row", '"devbox\\u002drow"'));
  const region = await ready();
  expect(region).not.toHaveTextContent("devbox");
  expect(editor().dom.querySelector(".cm-note-properties")).toBeNull();
});

test("a second pane and an immediate reopen both reread a row covered by a database subscription", async () => {
  function Table() {
    useTopicInvalidation("notes.changed", [["notes.row"]]);
    return null;
  }
  function Pane() {
    const { row } = useRow(path, true);
    return <span>{row?.row?.title}</span>;
  }
  const ui = (count: number) => (
    <RpcProvider client={wire.client}>
      <Table />
      {Array.from({ length: count }, (_, i) => (
        <Pane key={i} />
      ))}
    </RpcProvider>
  );
  const { rerender } = render(ui(1));
  await screen.findByText("점검");
  const before = wire.requests("notes.row").length;
  rerender(ui(2));
  await waitFor(() => expect(screen.getAllByText("점검")).toHaveLength(2));
  expect(wire.requests("notes.row").length).toBeGreaterThan(before);
  rerender(ui(0));
  const again = wire.requests("notes.row").length;
  rerender(ui(1));
  await screen.findByText("점검");
  expect(wire.requests("notes.row").length).toBeGreaterThan(again);
});

test("the issue points at its key and collapsing it releases the previous answer", async () => {
  const source = vi.fn();
  const front = prefix.replace("state: doing", 'extra: x\n"st\\u0061te": old');
  answer.row!.cells.state = { value: "old", issue: { kind: "invalid" } };
  const ui = (current: RowOfNote) => (
    <RpcProvider client={wire.client}>
      <RowPanel answer={current} front={front} reload={async () => current} onOpen={opened} onSource={source} />
    </RpcProvider>
  );
  const { rerender } = render(ui(answer));
  const action = () => screen.getByRole("button", { name: /상태.*확인 필요/ });
  await waitFor(() => expect(action()).toHaveAttribute("aria-disabled", "false"));
  fireEvent.click(action());
  fireEvent.click(await screen.findByText("원문에서 열기"));
  expect(source).toHaveBeenCalledWith(4);
  const fold = screen.getByRole("button", { name: "행 속성" });
  fireEvent.click(action());
  fireEvent.click(fold);
  rerender(ui({ ...answer, row: { ...answer.row!, cells: { state: { value: "done", issue: null } } } }));
  fireEvent.click(fold);
  expect(screen.getByRole("button", { name: /상태.*완료/ })).toBeVisible();
});
test("a pending value names this row's field and other rows' drafts stay out of the panel", async () => {
  const change = {
    field: answer.definition!.fields[0]!,
    row: "a",
    path,
    title: "점검",
    database: { path: "ops.md", id: "ops", fieldsRev: "b" },
    was: "doing",
    value: "done",
  };
  useRowChanges.setState({
    changes: {
      one: { ...change, state: "sending" },
      two: { ...change, path: "other.md", row: "b", title: "다른 행", state: "refused" },
    },
  });
  await open();
  const region = await ready();
  expect(within(region).getByRole("button", { name: /상태.*완료/ })).toHaveAttribute("aria-disabled", "true");
  expect(region).toHaveTextContent("저장하는 중");
  expect(region).not.toHaveTextContent("다른 행");
});

test("a warm row reopens after the document text arrives under a covering subscription", async () => {
  function Table() {
    useTopicInvalidation("notes.changed", [["notes.row"]]);
    return null;
  }
  function Prime() {
    const { row } = useRow(path, true);
    return <span>{row?.row?.title}</span>;
  }
  const journal = memoryJournal();
  wire.docs.write(key, note);
  const ui = (reopen: boolean) => (
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <NotesSession journal={journal} windowId="main" />
        <Table />
        {reopen ? <NoteView path={path} onOpen={opened} /> : <Prime />}
      </RpcProvider>
    </TooltipProvider>
  );
  const { rerender } = render(ui(false));
  await screen.findByText("점검");
  const earlier = wire.requests("notes.row").length;
  expect(docs().find(key)).toBeUndefined();
  rerender(ui(true));
  await waitFor(() => expect(editor().state.readOnly).toBe(false));
  await waitFor(() => expect(wire.requests("notes.row").length).toBeGreaterThan(earlier));
  expect(await ready()).toHaveTextContent("진행 중");
  await waitFor(() => expect(editor().dom.querySelector(".cm-note-properties")).toBeNull());
});
test("a renamed row keeps its invalid draft and its replacement never inherits it", async () => {
  const item = {
    field: answer.definition!.fields[1]!,
    path,
    row: "a",
    title: "점검",
    database: { path: "ops.md", id: "ops", fieldsRev: "b" },
    was: "2026-12-30",
    value: null,
    typed: "not-a-day",
    state: "invalid" as const,
  };
  useRowChanges.setState({ changes: { draft: item } });
  const ui = (id: string, file: string) => (
    <RpcProvider client={wire.client}>
      <RowPanel
        answer={{ ...answer, row: { ...answer.row!, id, path: file } }}
        front={prefix}
        reload={async () => answer}
        onOpen={opened}
        onSource={vi.fn()}
      />
    </RpcProvider>
  );
  const { rerender } = render(ui("a", "moved.md"));
  expect.soft(screen.queryByText(/not-a-day/)).toBeInTheDocument();
  expect.soft(screen.queryByRole("button", { name: "다시 고치기" })).toBeInTheDocument();
  expect.soft(screen.queryByRole("button", { name: "버리기" })).toBeInTheDocument();
  rerender(ui("b", path));
  expect(screen.queryByText(/not-a-day/)).toBeNull();
  expect(changes()[0]).toBe(item);
  expect(writes()).toHaveLength(0);
  wire.handlers["notes.row"] = ({ at }) => ({
    ...answer,
    row: { ...answer.row!, ...((at as { by: string }).by === "id" ? { path: "moved.md" } : { id: "b" }) },
  });
  wire.handlers["notes.row_update"] = () => ({ path: "moved.md", row: "a", value: "2026-12-31", left: null });
  rerender(ui("a", "moved.md"));
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "다시 고치기" })).toHaveAttribute("aria-disabled", "false"),
  );
  fireEvent.click(screen.getByRole("button", { name: "다시 고치기" }));
  const date = screen.getByPlaceholderText("2026-12-24");
  fireEvent.change(date, { target: { value: "2026-12-31" } });
  fireEvent.keyDown(date, { key: "Enter" });
  await waitFor(() =>
    expect(writes()[0]).toMatchObject({
      path: "moved.md",
      row: "a",
      change: { was: "2026-12-30", value: "2026-12-31" },
    }),
  );
  await waitFor(() => expect(changes()).toHaveLength(0));
});

test("untouched multi repair in header moves backwards without clearing", async () => {
  multi(["doing", "완료", "다른 값"], true);
  await open(note.replace("state: doing", "state: [doing, 완료, 다른 값]"));
  fireEvent.click(within(await ready()).getByRole("button", { name: /상태.*확인 필요/ }));
  fireEvent.click(await screen.findByRole("button", { name: "다른 값으로 고치기" }));
  await act(async () => {
    fireEvent.keyDown(screen.getByRole("listbox"), { key: "Tab", shiftKey: true });
  });
  expect(writes()).toHaveLength(0);
});

test.each(["before", "during"])(
  "our anonymous body save %s committing advances the captured revision",
  async (when) => {
    const body = note.replace("ops/a", "ops");
    answer.row!.id = null;
    answer.row!.rev = revOf(body).hash;
    wire.handlers["notes.row_update"] = () => ({ path, row: "a", value: "done", left: null });
    await open(body);
    const area = await ready();
    type("가");
    fireEvent.click(within(area).getByRole("button", { name: /상태.*진행 중/ }));
    const done = await screen.findByRole("option", { name: "완료" });
    if (when === "before")
      await act(async () => {
        docs().save(key);
        await docs().settled();
      });
    fireEvent.click(done);
    await waitFor(() => expect(writes()[0]).toMatchObject({ row: null, rev: revOf(body + "가").hash }));
    expect(disk()).toBe(body + "가");
  },
);
