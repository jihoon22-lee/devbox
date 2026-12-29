import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useToasts } from "../../../ui";
import { RenderedPreview } from "../RenderedPreview";
import { databasePage, NotesWire } from "../test-wire";
import { DatabaseBlock } from "./DatabaseBlock";
import { createSlot } from "./slot";
import * as tabs from "./ViewTabs";

afterEach(cleanup);
const code = '<pre><code class="language-devbox-db">definition</code></pre>';
test("only the first direct fence gets the host and drawing waits for focus to leave", async () => {
  const slot = createSlot();
  const task = vi.fn();
  const preview = (text: string, besideEditor = false) => (
    <RenderedPreview
      database={slot}
      besideEditor={besideEditor}
      onTask={task}
      result={{
        html: `<blockquote>${code}</blockquote><ul><li>${code}</li></ul>${code}${code}<p>${text}</p>`,
        mermaid: [],
      }}
    />
  );
  const { rerender } = render(preview("old"));
  expect(screen.getAllByText("definition")).toHaveLength(3);
  const input = document.createElement("input");
  input.dataset.task = "0";
  input.type = "checkbox";
  slot.host.append(input);
  input.focus();
  fireEvent.click(input);
  expect(task).not.toHaveBeenCalled();
  rerender(preview("new"));
  expect(input).toHaveFocus();
  expect(screen.getByText("old")).toBeInTheDocument();
  const next = slot.host.appendChild(document.createElement("button"));
  next.textContent = "next";
  await act(async () => next.focus());
  expect(next).toHaveFocus();
  expect(screen.getByText("old")).toBeInTheDocument();
  next.blur();
  expect(await screen.findByText("new")).toBeInTheDocument();
  expect(slot.host).toContainElement(input);
  rerender(preview("edit", true));
  expect(screen.getByText("데이터베이스는 편집 화면에 보입니다.")).toBeVisible();
  expect(slot.host.isConnected).toBe(false);
});
test("a deferred drawing cannot toggle the task now at an old offset", async () => {
  const slot = createSlot();
  const toggle = vi.fn(() => true);
  const preview = (first: string, second: string, locked?: string) => (
    <RenderedPreview
      database={slot}
      locked={locked}
      onTask={toggle}
      result={{
        html:
          code +
          `<ul><li><span data-task="2:0"></span>${first}</li><li><span data-task="10:0"></span>${second}</li></ul>`,
        mermaid: [],
      }}
    />
  );
  const { rerender } = render(preview("one", "two"));
  const old = screen.getByRole("checkbox", { name: "one" });
  const button = slot.host.appendChild(document.createElement("button"));
  button.focus();
  rerender(preview("one", "two", ""));
  expect(old).toBeDisabled();
  rerender(preview("two", "one"));
  expect(button).toHaveFocus();
  fireEvent.click(old);
  expect(toggle).not.toHaveBeenCalled();
  expect(old).toBeDisabled();
  expect(old).not.toBeChecked();
  button.blur();
  await waitFor(() => expect(old).not.toBeInTheDocument());
  const fresh = screen.getByRole("checkbox", { name: "one" });
  expect(fresh).toBeEnabled();
  fireEvent.click(fresh);
  expect(toggle).toHaveBeenCalledExactlyOnceWith(10, true);
});

const show = (wire: NotesWire) => {
  const source = vi.fn(),
    open = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <DatabaseBlock path="ops.md" text={() => "a\nb\nc\nd\ne\nf\ng\nh\ni"} onOpen={open} onSource={source} />
    </RpcProvider>,
  );
  return { source, open };
};
test("a missing definition is read on the next save, and a broken one points to source", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.database_view"] = () => {
    throw new RpcError("notes.not_found");
  };
  const { source } = show(wire);
  await screen.findByText("노트가 저장되면 데이터베이스가 보입니다.");
  wire.handlers["notes.database_view"] = () => ({
    problem: { kind: "bad_json", line: 5, paths: [] },
    view: null,
    groups: [],
  });
  act(() => wire.emit("notes.changed", { rev: "2", paths: ["ops.md"], databases: false }));
  await screen.findByText("JSON으로 읽을 수 없습니다. (5번째 줄)");
  expect(screen.queryByRole("button", { name: "속성…" })).toBeNull();
  expect(screen.queryByRole("button", { name: "보기 추가" })).toBeNull();
  expect(screen.getByText("5 e")).toHaveAttribute("data-problem");
  expect(screen.queryByText("1 a")).toBeNull();
  expect(screen.queryByText("9 i")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "원문에서 고치기" }));
  expect(source).toHaveBeenCalledWith(5);
});
test("an internal failure offers a retry, a duplicate offers only links to other pages", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.database_view"] = () => {
    throw new RpcError("internal");
  };
  const { open } = show(wire);
  await screen.findByText("노트 가운데 읽지 못한 것이 있어 답하지 못했습니다.");
  wire.handlers["notes.database_view"] = () => ({
    id: "ops",
    path: "ops.md",
    problem: { kind: "same_id", paths: ["ops.md", ...Array.from({ length: 19 }, (_, i) => i + ".md")] },
    view: null,
    groups: [],
  });
  fireEvent.click(screen.getByRole("button", { name: "다시 읽기" }));
  await waitFor(() => expect(screen.getByText(/20개/)).toBeVisible());
  expect(screen.queryByText("원문에서 고치기")).toBeNull();
  expect(screen.queryByText("ops.md")).toBeNull();
  fireEvent.click(screen.getByText("2.md"));
  expect(open).toHaveBeenCalledWith("2.md");
});

test("the selected view, filtered count and partial answers follow the daemon", async () => {
  const wire = new NotesWire();
  const names = [
    { id: "all", name: "전체", filters: [], columns: [] },
    { id: "mine", name: "내 일", filters: [{}], columns: [] },
  ];
  const push = vi.spyOn(useToasts.getState(), "push");
  let missing = false;
  wire.handlers["notes.database_view"] = ({ view }) => ({
    view: missing ? "all" : (view ?? "all"),
    definition: { views: missing ? names.slice(0, 1) : names },
    total: 40,
    count: 0,
    groups: [],
    incomplete: { scanning: true, failed: true, unread: 7, unreadPaths: ["a", "b", "c", "d", "e", "f", "g"] },
  });
  show(wire);
  fireEvent.click(await screen.findByRole("tab", { name: "내 일" }));
  await screen.findByText("40개 중 0개");
  expect(screen.getByText("필터에 맞는 행이 없습니다. 전체 40개.")).toBeVisible();
  expect(screen.getByText(/노트를 읽는 중입니다/)).toBeVisible();
  expect(screen.getByText(/2만 개/)).toBeVisible();
  expect(screen.getByText(/노트 7개에서 행 정보를 확인하지 못했습니다/)).toBeVisible();
  expect(screen.getByText("e")).toBeVisible();
  expect(screen.queryByText("f")).toBeNull();
  missing = true;
  act(() => wire.emit("notes.changed", { rev: "2", paths: [], databases: true }));
  await waitFor(() => expect(wire.requests("notes.database_view").at(-1)?.view).toBe("all"));
  expect(await screen.findByRole("tab", { selected: true })).toHaveTextContent("전체");
  missing = false;
  act(() => wire.emit("notes.changed", { rev: "3", paths: [], databases: true }, "3"));
  const restored = await screen.findByRole("tab", { name: "내 일" });
  const answer = wire.handlers["notes.database_view"]!;
  let finish!: () => void;
  wire.handlers["notes.database_view"] = (params) =>
    new Promise((resolve) => {
      finish = () => resolve(answer(params));
    });
  fireEvent.click(restored);
  await waitFor(() => expect(finish).toBeDefined());
  expect(screen.queryByText("0개")).toBeNull();
  expect(screen.getByRole("tab", { selected: true })).toHaveTextContent("내 일");
  await act(async () => finish());
  expect(await screen.findByText("40개 중 0개")).toBeVisible();
  expect(push).toHaveBeenCalledTimes(1);
  push.mockRestore();
});

test("returning to a cached database draws the view tabs once before the next reply", async () => {
  const wire = new NotesWire();
  wire.handlers["notes.database_view"] = () => databasePage("ops.md", "all");
  const page = (
    <RpcProvider client={wire.client}>
      <DatabaseBlock path="ops.md" text={() => ""} onOpen={vi.fn()} onSource={vi.fn()} />
    </RpcProvider>
  );
  const { rerender } = render(page);
  await screen.findByRole("grid");
  rerender(<RpcProvider client={wire.client}>{null}</RpcProvider>);
  const draw = vi.spyOn(tabs, "ViewTabs");
  try {
    // Only count the synchronous return. Subscription acknowledgements and refreshes arrive later.
    rerender(page);
    expect(screen.getByRole("tab", { selected: true })).toHaveTextContent("전체");
    expect(draw).toHaveBeenCalledTimes(1);
  } finally {
    draw.mockRestore();
  }
});

test("the tab strip stays focused through a cold selection and a failed read", async () => {
  const wire = new NotesWire();
  let fail!: () => void;
  const tabs = [
    { id: "a", name: "첫째", filters: [], columns: [] },
    { id: "b", name: "둘째", filters: [], columns: [] },
  ];
  wire.handlers["notes.database_view"] = ({ view }) =>
    view === "b"
      ? new Promise((_, reject) => {
          fail = () => reject(new RpcError("internal"));
        })
      : { view: "a", definition: { views: tabs }, total: 0, count: 0, groups: [] };
  show(wire);
  const a = await screen.findByRole("tab", { name: "첫째" });
  const b = screen.getByRole("tab", { name: "둘째" });
  a.focus();
  fireEvent.keyDown(a, { key: "ArrowRight" });
  expect(b).toHaveFocus();
  expect(screen.queryByText("행이 없습니다.")).toBeNull();
  await act(async () => fail());
  await screen.findByRole("alert");
  expect(b).toHaveFocus();
  fireEvent.keyDown(b, { key: "ArrowLeft" });
  expect(a).toHaveFocus();
  expect(await screen.findByText("행이 없습니다.")).toBeVisible();
});

test("remove the last view by name, then offer a table and explain the unavailable board", async () => {
  const wire = new NotesWire();
  const page = databasePage("ops.md", "all");
  const definition = page.definition!;
  definition.views = definition.views.slice(0, 1);
  wire.handlers["notes.database_view"] = () => ({
    ...page,
    groups: [],
    total: 0,
    count: 0,
    view: definition.views[0]?.id ?? null,
  });
  wire.handlers["notes.database_update"] = () => {
    definition.views = [];
    return { definition };
  };
  show(wire);
  const menu = await screen.findByRole("button", { name: "전체 메뉴" });
  fireEvent.keyDown(menu, { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: "보기 삭제" }));
  expect(await screen.findByText("‘전체’ 보기를 지웁니다. 행과 다른 보기는 그대로입니다.")).toBeVisible();
  expect(wire.requests("notes.database_update")).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "삭제" }));
  await screen.findByText("보기가 없습니다.");
  const add = screen.getByRole("button", { name: "보기 추가" });
  fireEvent.keyDown(add, { key: "Enter" });
  expect(await screen.findByRole("menuitem", { name: "보드" })).toHaveAttribute("aria-disabled", "true");
  expect(screen.getByText("상태나 선택 속성이 있어야 합니다.")).toBeVisible();
  fireEvent.click(screen.getByRole("menuitem", { name: "표" }));
  await screen.findByRole("dialog", { name: "보기 설정" });
  expect(screen.getByLabelText("이름")).toHaveValue("표");
  expect(wire.requests("notes.database_update")).toEqual([
    { path: "ops.md", id: "ops", rev: "a", change: { kind: "remove_view", id: "all" } },
  ]);
});
