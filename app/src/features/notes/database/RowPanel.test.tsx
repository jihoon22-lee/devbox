import { undo } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { RpcError } from "../../../rpc/client";
import type { RowOfNote } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { keyId, memoryJournal } from "../../documents/offlineJournal";
import { useDocuments } from "../../documents/store";
import { NoteView } from "../NoteView";
import { noteKey } from "../notePaths";
import { useNoteViews } from "../noteViews";
import { NotesSession } from "../session";
import { NotesWire } from "../test-wire";
import { useRowChanges } from "./rowChanges";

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
      cells: { state: { value: "doing", issue: null }, due: { value: "2026-12-30", issue: null } },
    },
  };
  wire.handlers["notes.row"] = () => answer;
  wire.handlers["notes.render"] = () => ({ html: "<p>본문</p>", mermaid: [] });
});
afterEach(() => {
  cleanup();
  opened.mockClear();
  useRowChanges.setState({ changes: {} });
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
