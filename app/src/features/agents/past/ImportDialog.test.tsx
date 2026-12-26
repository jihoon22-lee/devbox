import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { useCommands } from "../../../shell/commands";
import { activePane } from "../../../workbench/layout";
import { resetWorkbench, useWorkbench } from "../../../workbench/store";
import { ProjectWire } from "../../projects/test-wire";
import { AgentCommands } from "../AgentCommands";
import { AgentDataProvider } from "../AgentData";
import { forgetCheck } from "../chat/recordCheck";
import { forgetWindow } from "../chat/submission";
import { mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { forgetChanges } from "../chat/useConfigure";
import { HistoryPage } from "../history/HistoryPage";
import { chatTask, profiles } from "../test-fixtures";
import { AloneDialog } from "./AloneDialog";
import { importText, pastText } from "./carryText";
import { ImportDialog } from "./ImportDialog";

beforeEach(() => {
  resetWorkbench();
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
});
afterEach(cleanup);
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const change = (name: string, value: string) => fireEvent.change(screen.getByLabelText(name), { target: { value } });
const list = "agents.import_candidates",
  read = "agents.import_session";
const entry = { id: "123456789", title: "하나\u202e", updatedMs: 1, task: null };
const page = { state: "list", items: [entry], next: null, alone: false };
async function mount(tool = "codex") {
  const wire = new ProjectWire();
  const onClose = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <ImportDialog onClose={onClose} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.profiles", { items: [{ ...profiles[0], id: tool, label: tool, hooks: tool }, profiles[0]] }),
  );
  await waitFor(() => expect(screen.getByLabelText("도구")).toHaveValue(tool));
  change("폴더", "/one");
  return { wire, onClose };
}
async function find(wire: ProjectWire, result: unknown = page) {
  fireEvent.click(button("찾기"));
  await waitFor(() => expect(wire.requests(list)).toHaveLength(1));
  await act(async () => wire.reply(list, result));
}
test("import_asks_nothing_before_a_press", async () => {
  const { wire } = await mount();
  change("도구", "claude");
  expect(wire.requests(list)).toHaveLength(0);
  await find(wire, { state: "byId" });
  await screen.findByText(/대화 ID 전체를 넣으세요/);
  expect(wire.request(list).params).toEqual({ profile: "claude", folder: "/one" });
  expect(wire.requests(read)).toHaveLength(0);
});
test("a failed fresh search drops the previous choice", async () => {
  const { wire } = await mount();
  await find(wire);
  fireEvent.click(button(/12345678/));
  fireEvent.click(button("찾기"));
  await waitFor(() => expect(wire.requests(list)).toHaveLength(2));
  await act(async () => wire.fail(list));
  expect(screen.queryByRole("button", { name: /12345678/ })).toBeNull();
  expect(screen.queryByRole("button", { name: "가져오기" })).toBeNull();
  expect(wire.requests(read)).toHaveLength(0);
});

test("a later page keeps the selection and opens a known task without a read", async () => {
  const { wire } = await mount();
  await find(wire, { ...page, next: "more" });
  fireEvent.click(button(/12345678/));
  fireEvent.click(button("더 보기"));
  await waitFor(() => expect(wire.requests(list)).toHaveLength(2));
  expect(wire.request(list, 1).params).toEqual({ folder: "/one", profile: "codex", cursor: "more" });
  expect(button(/12345678/)).toHaveAttribute("aria-pressed", "true");
  await act(async () =>
    wire.reply(list, {
      ...page,
      items: [{ ...entry, id: "987654321", task: { id: "known", title: "가져옴", closed: true } }],
    }),
  );
  fireEvent.click(button(/Devbox에 있음/));
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "known" });
  expect(wire.requests(read)).toHaveLength(0);
});

test("a refused import retries only the same selection", async () => {
  const { wire } = await mount();
  await find(wire);
  change("대화 ID", "old");
  fireEvent.click(button("가져오기"));
  await waitFor(() => expect(wire.requests(read)).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request(read).id,
      error: { code: "agents.import_refused", detail: { reason: "folderSettings" } },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("믿는 설정만 허용하세요.");
  expect(screen.getByLabelText("대화 ID")).toHaveValue("old");
  fireEvent.click(button("다시 시도"));
  await waitFor(() => expect(wire.requests(read)).toHaveLength(2));
  expect(wire.request(read, 1).params).toEqual(wire.request(read).params);
  await act(async () => wire.reply(read, { task: chatTask("existing", "closed"), existing: true }));
  expect(activePane(useWorkbench.getState().layout)).toEqual({ kind: "agent", id: "existing" });
});

test("import_says_use_elsewhere_is_unknown", async () => {
  const { wire, onClose } = await mount();
  expect(screen.getByText("읽기만 합니다. 원래 대화는 바뀌지 않습니다.")).toBeVisible();
  expect(
    screen.getByText("다른 곳에서 지금 쓰고 있는지는 알 수 없습니다. 이어서 하기 전에 한 번 묻습니다."),
  ).toBeVisible();
  await find(wire);
  const input = screen.getByLabelText("대화 ID");
  fireEvent.compositionStart(input);
  change("대화 ID", "가");
  fireEvent.keyDown(input, { key: "Escape", isComposing: true });
  fireEvent.click(button("가져오기"));
  expect(onClose).not.toHaveBeenCalled();
  expect(wire.requests(read)).toHaveLength(0);
  fireEvent.compositionEnd(input);
});

test("a_late_list_of_another_folder_is_dropped", async () => {
  const { wire } = await mount();
  fireEvent.click(button("찾기"));
  await waitFor(() => expect(wire.requests(list)).toHaveLength(1));
  change("폴더", "/two");
  fireEvent.click(button("찾기"));
  await waitFor(() => expect(wire.requests(list)).toHaveLength(2));
  await act(async () => wire.reply(list, page));
  expect(await screen.findByText(/하나/)).toHaveTextContent("하나\\u{202e}");
  await act(async () => wire.deliver({ type: "response", id: wire.request(list).id, result: { state: "byId" } }));
  expect(screen.queryByText(/목록을 알려 주지/)).toBeNull();
  expect(screen.getByText(/하나/)).toBeVisible();
  change("도구", "claude");
  expect(screen.queryByText(/하나/)).toBeNull();
});

test.each(["antigravity", "codex", "opencode"])("antigravity_is_confirmed_before_it_is_read", async (tool) => {
  const { wire, onClose } = await mount(tool);
  const alone = tool === "antigravity";
  await find(wire, { ...page, alone });
  fireEvent.click(await screen.findByRole("button", { name: /12345678/ }));
  fireEvent.click(button("가져오기"));
  if (alone) {
    expect(screen.getByText(/Antigravity 대화는 읽기만 해도/)).toBeVisible();
    fireEvent.click(button("취소"));
    expect(wire.requests(read)).toHaveLength(0);
    change("대화 ID", "other");
    fireEvent.click(button("가져오기"));
    fireEvent.click(button("돌고 있지 않습니다. 가져오기"));
  }
  await waitFor(() => expect(wire.requests(read)).toHaveLength(1));
  expect(wire.request(read).params).toEqual({
    profile: tool,
    folder: "/one",
    projectId: null,
    conversation: alone ? "other" : entry.id,
    requestId: expect.any(String),
    ...(alone && { alone: true }),
  });
  await act(async () => wire.reply(read, { task: chatTask("new", "closed"), existing: false }));
  await waitFor(() => expect(onClose).toHaveBeenCalled());
});

test("the selected Antigravity row alone is read after a yes", async () => {
  const { wire } = await mount("antigravity");
  await find(wire, { ...page, alone: true, items: [entry, { ...entry, id: "chosen-exact" }] });
  fireEvent.click(button(/chosen-e/));
  fireEvent.click(button("가져오기"));
  expect(wire.requests(read)).toHaveLength(0);
  fireEvent.click(button("돌고 있지 않습니다. 가져오기"));
  await waitFor(() => expect(wire.requests(read)).toHaveLength(1));
  expect(wire.request(read).params).toMatchObject({ conversation: "chosen-exact", alone: true });
});
test("a sign-in refusal offers the retry named in its text", async () => {
  const { wire } = await mount();
  await find(wire);
  change("대화 ID", "old");
  fireEvent.click(button("가져오기"));
  await waitFor(() => expect(wire.requests(read)).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request(read).id,
      error: { code: "agents.import_refused", detail: { reason: "signIn" } },
    }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("[다시 확인]");
  fireEvent.click(button("다시 확인"));
  await waitFor(() => expect(wire.requests(read)).toHaveLength(2));
});
test.each(["claude", "codex", "opencode", "antigravity"])("the_loss_is_named_for_the_tool", (tool) => {
  render(<AloneDialog tool={tool} onAnswer={vi.fn()} />);
  expect(screen.getByRole("dialog")).toHaveTextContent(
    tool === "codex"
      ? "닫은 지 1분이 안 되었으면"
      : tool === "opencode"
        ? "다른 화면에는 보이지 않습니다."
        : "한쪽에서 주고받은 내용이 말없이 없어집니다.",
  );
});

test("without_import_the_past_ones_still_work", async () => {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AgentCommands allowImport={false} />
        <HistoryPage allowImport={false} />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(useCommands.getState().items.has("agents.history")).toBe(true));
  expect(useCommands.getState().items.has("agents.import")).toBe(false);
  expect(screen.queryByText("대화 가져오기")).toBeNull();
  forgetCheck("c");
  forgetChanges();
  forgetWindow();
  sizedList({ width: 800, height: 600, row: 100 });
  const old = await mountTab({}, { ...chatTask("c", "closed"), imported: true });
  await act(async () =>
    old.reply("agents.past", { carryOn: { state: "ready", alone: true }, before: null, after: [] }),
  );
  expect(await screen.findByRole("button", { name: "이어서 하기" })).toBeVisible();
});

test("texts_of_every_reason", () => {
  for (const reason of [
    "open",
    "running",
    "command",
    "neverUsed",
    "folderGone",
    "recordGone",
    "tool",
    "unreadable",
  ] as const)
    expect(pastText(reason, "Codex")).toBeTruthy();
  for (const reason of ["changes", "notFound", "otherFolder", "folderSettings", "signIn", "failed"] as const)
    expect(importText(reason, "Codex")).toBeTruthy();
});
