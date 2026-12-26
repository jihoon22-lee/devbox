import { act, cleanup, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { pageSource } from "../../../shell/startSource";
import { activePane } from "../../../workbench/layout";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench, useWorkbench } from "../../../workbench/store";
import { feedOf } from "../chat/feed";
import { useParts } from "../chat/parts/parts";
import { answerRows, frames, sizedList, timelinePage } from "../chat/testing";
import { forgetJump, jumpTo } from "../chat/useJumpTo";
import { forget } from "../history/useForget";
import type { AgentTask } from "../model";
import { chatTask, conversation, task } from "../test-fixtures";
import { renderAgents, settle } from "../test-panes";
import { useAgentsUi } from "../ui";
import { useDrafts } from "./drafts";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => <div data-testid="terminal" /> }));

let list: ReturnType<typeof sizedList>;
beforeEach(() => {
  resetWorkbench();
  forgetJump();
  localStorage.clear();
  useAgentsUi.setState({ detailTabs: {} });
  useDrafts.setState({ text: {} });
  list = sizedList({ width: 800, height: 400, row: 40 });
});
afterEach(cleanup);

const DELETED = "기록을 지운 작업입니다.";
const PAST = "지난 대화 내용";
const moved = (state: AgentTask["state"] = "running"): AgentTask => ({ ...task("m", state), wasChat: true });
const tabNames = () =>
  within(detail())
    .getAllByRole("tab")
    .map((tab) => tab.textContent);
const detail = () => screen.getByRole("article", { name: "에이전트 작업 상세" });
const chosen = () => within(detail()).getByRole("tab", { selected: true }).textContent;
const shown = () => activePane(useWorkbench.getState().layout);

async function mount(each: AgentTask, tasks = [each]) {
  const { wire, view } = await renderAgents(tasks, { gets: [each] });
  Object.assign(wire.handlers, {
    "agents.timeline": () => timelinePage(answerRows(1, 60), 1),
    "agents.conversation": () => conversation(each.id, { process: "off" }),
    "agents.past": () => ({ carryOn: { state: "ready" }, before: null, after: [], leaves: {} }),
  });
  await act(async () => void openTarget({ kind: "agent", id: each.id }, { place: "preview" }));
  await screen.findByRole("article", { name: "에이전트 작업 상세" });
  return { wire, view };
}

test("a confirmed deletion immediately detaches the folder even before a failed refresh", async () => {
  const each = { ...task("tombstone", "closed"), location: "directory" as const };
  const { wire } = await mount(each, []);
  expect(pageSource()).toMatchObject({ path: each.workdir });
  delete wire.handlers["agents.get"];
  act(() => forget([each.id]));
  expect(pageSource()).toBeUndefined();
  expect(screen.queryByRole("article")).toBeNull();
  expect(await screen.findByText(DELETED)).toBeVisible();
});

test("a moved task can recover local quotes after losing the reply exactly once", async () => {
  const each = moved();
  useParts.getState().change(each.id, (now) => ({
    ...now,
    quotes: [
      { id: "q", source: { kind: "terminal", title: "셸" }, text: "남은 인용", masked: 0, atMs: 1, note: "내 의견" },
    ],
  }));
  const { view } = await mount(each);
  const button = await screen.findByRole("button", { name: "인용을 터미널 초안에 넣기" });
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("full");
  });
  await userEvent.click(button);
  write.mockRestore();
  expect(useParts.getState().parts.m?.quotes).toHaveLength(1);
  await userEvent.click(button);
  expect(useDrafts.getState().text.m?.match(/남은 인용/g)).toHaveLength(1);
  expect(useDrafts.getState().text.m).toMatch(/남은 인용[\s\S]*내 의견/);
  view.unmount();
  await mount(each);
  expect(screen.queryByRole("button", { name: "인용을 터미널 초안에 넣기" })).toBeNull();
});

test("a closed moved task keeps its quotes readable across reopening until copied", async () => {
  const each = moved("closed");
  useParts.getState().change(each.id, (now) => ({
    ...now,
    quotes: [
      { id: "q", source: { kind: "terminal", title: "셸" }, text: "남은 인용", masked: 0, atMs: 1, note: "내 의견" },
    ],
  }));
  const { view } = await mount(each, []);
  const recovered = () => screen.getByRole("group", { name: "남은 인용" });
  expect(screen.queryByRole("button", { name: "인용을 터미널 초안에 넣기" })).toBeNull();
  expect(recovered()).toHaveTextContent(/남은 인용.*내 의견/);
  const writeText = vi.fn().mockRejectedValueOnce(new Error("busy")).mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
  await userEvent.click(within(recovered()).getByRole("button", { name: "복사" }));
  expect(await within(recovered()).findByRole("alert")).toBeVisible();
  view.unmount();
  await mount(each, []);
  expect(recovered()).toHaveTextContent(/남은 인용.*내 의견/);
  await userEvent.click(within(recovered()).getByRole("button", { name: "복사" }));
  expect(writeText).toHaveBeenLastCalledWith(expect.stringMatching(/남은 인용[\s\S]*내 의견/));
  expect(useParts.getState().parts.m?.quotes).toBeUndefined();
  expect(useDrafts.getState().text.m).toBeUndefined();
});

test("a_moved_task_says_what_is_missing", async () => {
  const { wire } = await mount(moved());
  expect(tabNames().slice(0, 2)).toEqual(["터미널", PAST]);
  // The terminal is what goes on, and its box sends to it.
  expect(chosen()).toBe("터미널");
  expect(within(detail()).getByLabelText("에이전트에게 보낼 지시")).toBeInTheDocument();
  await userEvent.click(within(detail()).getByRole("tab", { name: PAST }));
  expect(await within(detail()).findByText("터미널에서 이어서 한 부분은 이 기록에 없습니다.")).toBeInTheDocument();
  // The box of the terminal is no place to write in while the conversation is read.
  expect(within(detail()).queryByRole("textbox")).toBeNull();
  expect(within(detail()).queryByRole("group", { name: "지난 대화" })).toBeNull();
  await userEvent.click(within(detail()).getByRole("button", { name: "이어서 지시" }));
  expect(chosen()).toBe("터미널");
  expect(within(detail()).getByLabelText("에이전트에게 보낼 지시")).toBeInTheDocument();
  expect(wire.requests("agents.send")).toHaveLength(0);
});

test.each([
  ["merged", null],
  ["archived", "목록에서 정리한 작업입니다"],
] as const)("a closed task of a terminal is the screen it was: %s", async (closedHow, title) => {
  await renderAgents([], { gets: [{ ...task("t", "closed"), closedHow }] });
  await act(async () => void openTarget({ kind: "agent", id: "t" }));
  if (title) expect(await screen.findByText(title)).toBeInTheDocument();
  else {
    await screen.findByRole("article", { name: "에이전트 작업 상세" });
    expect(tabNames()).not.toContain(PAST);
  }
});

test.each([
  ["a conversation", { ...chatTask("c", "closed"), closedHow: "archived" as const }, "대화"],
  ["one that went on in a terminal", { ...moved("closed"), closedHow: "archived" as const }, PAST],
])("%s that was tidied from the list can still be read", async (_, each, tab) => {
  await mount(each, []);
  await userEvent.click(within(detail()).getByRole("tab", { name: tab }));
  expect(await within(detail()).findByRole("group", { name: "지난 대화" })).toBeInTheDocument();
  await list.resized();
  expect(within(detail()).queryByRole("textbox")).toBeNull();
});

test.each([
  ["a conversation left at its files", chatTask("c", "closed"), "files", "대화"],
  ["one that went on in a terminal", moved("closed"), "terminal", PAST],
])("a_found_line_opens_its_row: %s", async (_, each, before, after) => {
  useAgentsUi.getState().setDetailTab(each.id, before);
  const { wire } = await mount(each, []);
  const show = vi.spyOn(feedOf(wire.client, each.id), "show");
  expect(chosen()).not.toBe(after);
  act(() => jumpTo(each.id, 5));
  await waitFor(() => expect(chosen()).toBe(after));
  await waitFor(() => expect(show).toHaveBeenCalledWith(5));
  await list.resized();
  await frames(8);
  await list.resized();
  // Once: the user may leave the tab again.
  await userEvent.click(within(detail()).getByRole("tab", { name: "파일" }));
  await settle();
  expect(chosen()).toBe("파일");
});

const notFound = (wire: Awaited<ReturnType<typeof renderAgents>>["wire"], id: string) =>
  act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.get", -1).id,
      error: { code: "agents.not_found", detail: { id } },
    }),
  );

test("a_deleted_task_says_so_in_its_tab", async () => {
  const { wire } = await renderAgents([]);
  delete wire.handlers["agents.get"];
  // As a tab that a saved layout brings back.
  await act(async () => void openTarget({ kind: "agent", id: "gone" }));
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await notFound(wire, "gone");
  await waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(1));
  expect(wire.request("agents.deleted").params).toEqual({ ids: ["gone"] });
  // Until it is known, what is known: there is no such task.
  expect(screen.getByRole("alert")).toHaveTextContent("에이전트 작업을 찾을 수 없습니다");
  await act(async () => wire.reply("agents.deleted", { ids: ["gone"] }));
  expect(await screen.findByText(DELETED)).toBeInTheDocument();
  expect(screen.queryByRole("alert")).toBeNull();
  // Not by itself: the layout is the user's.
  expect(shown()).toEqual({ kind: "agent", id: "gone" });
  await userEvent.click(screen.getByRole("button", { name: "닫기" }));
  expect(useWorkbench.getState().layout.tabs).toHaveLength(0);
});

test("a task that was never there is no deleted one", async () => {
  const { wire } = await renderAgents([]);
  delete wire.handlers["agents.get"];
  wire.handlers["agents.deleted"] = () => ({ ids: [] });
  await act(async () => void openTarget({ kind: "agent", id: "never" }));
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await notFound(wire, "never");
  await waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(1));
  await settle();
  expect(screen.queryByText(DELETED)).toBeNull();
  expect(screen.getByRole("alert")).toHaveTextContent("에이전트 작업을 찾을 수 없습니다");
  expect(screen.getByRole("button", { name: "닫기" })).toBeInTheDocument();
});

test("a task that is deleted while it is looked at says so", async () => {
  const each = chatTask("c", "closed");
  const { wire } = await mount(each, []);
  delete wire.handlers["agents.get"];
  wire.handlers["agents.deleted"] = () => ({ ids: ["c"] });
  const before = wire.requests("agents.get").length;
  const sub = wire.sent.find(({ type, topic }) => type === "subscribe" && topic === "agents.history_deleted")!;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "9", payload: { ids: ["c"] } }));
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(before + 1));
  await notFound(wire, "c");
  expect(await screen.findByText(DELETED)).toBeInTheDocument();
  expect(screen.queryByRole("article")).toBeNull();
  expect(shown()).toEqual({ kind: "agent", id: "c" });
});
