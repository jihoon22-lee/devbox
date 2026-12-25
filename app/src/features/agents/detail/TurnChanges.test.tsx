import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { watchInput } from "../../../workbench/input";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { feedOf } from "../chat/feed";
import { partsOf, useParts } from "../chat/parts/parts";
import { mountTab } from "../chat/test-tab";
import { answerRows, row, sizedList, timelinePage, wired } from "../chat/testing";
import { chatTask, conversation, task } from "../test-fixtures";
import { renderAgents } from "../test-panes";
import { useAgentsUi } from "../ui";
import { TurnChanges } from "./TurnChanges";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => null }));
const rpc = "agents.turn_changes";
const button = (name: string) => screen.getByRole("button", { name });
const tab = (name: string) => screen.getByRole("tab", { name });
const file = { path: "one.ts", change: { type: "edit" as const }, diff: "-before\n+after", leftOut: 0 };
const item = row(2, { kind: "files", files: [file], more: 0, status: "done" }, { turn: "first" });
const turn = {
  turn: "last",
  startedMs: 1000,
  running: false,
  files: [],
  more: 0,
  commands: 0,
  cut: false,
  previous: "first",
  next: null,
};
const step = { ...file, position: 2, atMs: 2000 };

beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useParts.setState({ parts: {} });
  useAgentsUi.setState({ detailTabs: {} });
  sizedList({ width: 800, height: 400, row: 40 });
});
afterEach(cleanup);

async function mount(each = chatTask("c") as ReturnType<typeof task>) {
  const { wire } = await renderAgents([each]);
  Object.assign(wire.handlers, {
    "agents.timeline": () => timelinePage([item], 1),
    "agents.conversation": () => conversation(each.id),
  });
  await act(async () => void openTarget({ kind: "agent", id: each.id }));
  await screen.findByRole("article", { name: "에이전트 작업 상세" });
  return wire;
}

test.each([true, false])("quote the displayed turn with only its reported numbers: %s", async (numbered) => {
  const wire = await mount();
  const diff = numbered ? "@@ -7 +8,2 @@\n-before\n+secret\n+after" : "-before\n+secret";
  wire.handlers["secrets.mask"] = ({ text }) => ({ text: String(text).replace("secret", "[REDACTED]"), count: 1 });
  await userEvent.click(tab("변경"));
  await userEvent.click(button("이번 회차"));
  await act(async () => wire.reply(rpc, { ...turn, files: [{ path: file.path, steps: [{ ...step, diff }] }] }));
  await screen.findByText(numbered ? "secret" : "+secret");
  if (numbered) {
    fireEvent.click(button("변경 후 8줄"));
    fireEvent.click(button("변경 후 9줄"), { shiftKey: true });
  } else fireEvent.click(button("+secret"));
  fireEvent.click(button("지시에 인용"));
  await waitFor(() => expect(partsOf("c").quotes).toHaveLength(1));
  const [quote] = partsOf("c").quotes;
  expect(quote?.source).toEqual({
    kind: "turn",
    task: "c",
    turn: "last",
    path: file.path,
    ...(numbered ? { side: "new", from: 8, to: 9 } : {}),
  });
  expect(quote?.text).toBe(numbered ? "[REDACTED]\nafter" : "+[REDACTED]");
  expect(localStorage.getItem("devbox.agentParts")).not.toContain("secret");
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test("전체 변경 comes first and a file row opens its own turn across tab changes", async () => {
  const wire = await mount();
  await userEvent.click(tab("변경"));
  expect(button("전체 변경")).toHaveAttribute("aria-pressed", "true");
  expect(wire.requests(rpc)).toHaveLength(0);
  await userEvent.click(tab("대화"));
  const jump = await screen.findByRole("button", { name: "이 회차의 변경" });
  const unwatch = watchInput(window);
  const box = screen.getByRole("textbox");
  fireEvent.compositionStart(box);
  fireEvent.click(jump);
  expect(wire.requests(rpc)).toHaveLength(0);
  fireEvent.compositionEnd(box);
  unwatch();
  await userEvent.click(jump);
  expect(wire.requests(rpc).at(-1)?.params).toEqual({ id: "c", turn: "first" });
  await act(async () =>
    wire.reply(rpc, {
      ...turn,
      turn: "first",
      previous: null,
      next: "last",
      files: [{ path: file.path, steps: [step, { ...step, position: 4, diff: "@@ -7 +8 @@\n-a\n+b" }] }],
    }),
  );
  const first = await screen.findByText("+after");
  expect(first.closest("[data-turn]")).toHaveAttribute("data-turn", "first");
  expect(first.closest("[data-step]")).toHaveAttribute("data-step", "2");
  expect(first.closest("[data-step]")?.querySelector("code")).toBeNull();
  expect(screen.getByText("8").closest("[data-step]")).toHaveAttribute("data-step", "4");
  await userEvent.click(tab("대화"));
  await userEvent.click(tab("변경"));
  expect(button("이번 회차")).toHaveAttribute("aria-pressed", "true");
  expect(wire.requests(rpc).at(-1)?.params).toEqual({ id: "c", turn: "first" });
});

test("a_turn_without_reports_is_not_called_unchanged", async () => {
  const wire = await mount();
  await userEvent.click(tab("변경"));
  await userEvent.click(button("이번 회차"));
  expect(wire.requests(rpc).at(-1)?.params).toEqual({ id: "c" });
  expect(screen.getByText("도구가 알린 편집만 보입니다.")).toBeVisible();
  await act(async () => wire.reply(rpc, { ...turn, commands: 1 }));
  await screen.findByText("이 회차에 명령 1개를 실행했습니다. 명령으로 바뀐 파일은 구분할 수 없습니다.");
  expect(screen.getByText("이 회차에 도구가 알린 편집이 없습니다.")).toBeVisible();
  expect(screen.queryByText("바뀐 파일이 없습니다")).toBeNull();
  await userEvent.click(button("이전 회차"));
  expect(screen.getByText(/명령 1개/)).toBeVisible();
  expect(screen.queryByText("이 회차에 도구가 알린 편집이 없습니다.")).toBeNull();
  await act(async () => wire.fail(rpc));
  await userEvent.click(await screen.findByRole("button", { name: "다시 시도" }));
  expect(wire.requests(rpc).at(-1)?.params).toEqual({ id: "c", turn: "first" });
  await act(async () =>
    wire.reply(rpc, {
      ...turn,
      turn: "first",
      more: 3,
      cut: true,
      files: [
        { path: "<img>\u202e", steps: [{ ...step, diff: "+<img>\u202e", leftOut: 44 }] },
        { path: "two.ts", steps: [{ ...step, position: 5, diff: "" }] },
      ],
    }),
  );
  await screen.findByText("파일 3개가 더 있지만 저장하지 않았습니다.");
  expect(screen.getByText("가운데 44바이트가 빠졌습니다")).toBeVisible();
  expect(screen.getByText("변경 내용을 저장하지 않았습니다")).toBeVisible();
  expect(screen.getByText("<img>\\u{202e}")).toBeVisible();
  expect(screen.getByText("+<img>\\u{202e}")).toBeVisible();
  await userEvent.click(button("파일 보기"));
  expect(tab("파일")).toHaveAttribute("aria-selected", "true");
});

test("no turn, folder changes and a terminal task", async () => {
  const wire = await mount({ ...chatTask("c"), baseBranch: null });
  await userEvent.click(tab("변경"));
  expect(wire.requests("folders.open")).toHaveLength(1);
  await userEvent.click(button("이번 회차"));
  await act(async () => wire.reply(rpc, { ...turn, turn: null, startedMs: null, previous: null }));
  await screen.findByText("아직 답변이 없습니다.");
  await userEvent.click(button("전체 변경 보기"));
  expect(button("전체 변경")).toHaveAttribute("aria-pressed", "true");
  cleanup();
  resetWorkbench();
  await mount(task("t", "idle"));
  await userEvent.click(tab("변경"));
  expect(screen.queryByText("이번 회차")).toBeNull();
});

test("only a closed files row refreshes a running turn and a late reply cannot replace it", async () => {
  const active = { id: "last", startedMs: 1000, by: "user" as const };
  const wire = await mountTab({ turn: active });
  await wire.become({ turn: active });
  const view = (turn?: string) => <TurnChanges id="c" turn={turn} visit={() => {}} all={() => {}} />;
  await act(async () => wire.show(view()));
  const feed = wired(wire);
  await waitFor(() => expect(wire.requests(rpc)).toHaveLength(1));
  await act(async () => wire.reply(rpc, { ...turn, running: true }));
  await screen.findByText("답변 중");
  const open = { ...item, turn: "last", open: true };
  const since = feed.reads().length;
  await act(async () => feed.notice(2, [], 0, "c"));
  await feed.asked(since + 1);
  await feed.reply(timelinePage([open], 2));
  await act(async () => feed.notice(2, [{ position: 2, part: 1, text: "조각" }], 0, "c"));
  expect(wire.requests(rpc)).toHaveLength(1);
  await act(async () => feed.notice(3, [], 0, "c"));
  await feed.asked(since + 2);
  await feed.reply(timelinePage([{ ...open, open: false }], 3));
  await waitFor(() => expect(wire.requests(rpc)).toHaveLength(2));
  const late = wire.request(rpc, -1).id;
  await act(async () => wire.show(view("first")));
  await act(async () => wire.reply(rpc, { ...turn, turn: "first", commands: 2 }));
  await screen.findByText(/명령 2개/);
  await act(async () => wire.deliver({ type: "response", id: late, result: turn }));
  expect(screen.getByText(/명령 2개/)).toBeVisible();
});

test("a closed edit beyond the retained window refreshes once without moving it", async () => {
  const active = { id: "last", startedMs: 1000, by: "user" as const };
  const wire = await mountTab({ turn: active });
  const held = feedOf(wire.client, "c");
  const feed = wired(wire);
  await act(async () => wire.show(<TurnChanges id="c" visit={() => {}} all={() => {}} />));
  await wire.become({ turn: active });
  await act(async () => wire.reply(rpc, { ...turn, running: true }));
  const since = feed.reads().length;
  held.place(1);
  await act(async () => feed.notice(2, [], 0, "c"));
  await feed.asked(since + 1);
  await feed.reply(timelinePage(answerRows(2, 1100), 2));
  expect(held.edges().newer).toBe(true);
  const before = held.positions();
  const close = async (change: number, turn: string, open = false) => {
    await act(async () => feed.notice(change, [], 0, "c"));
    await feed.asked(since + change - 1);
    await feed.reply(timelinePage([{ ...item, turn, open, position: 1101 }], change));
  };
  await close(3, "other");
  await close(4, "last", true);
  expect(wire.requests(rpc)).toHaveLength(1);
  await close(5, "last");
  expect(wire.requests(rpc)).toHaveLength(2);
  await close(6, "last");
  expect(wire.requests(rpc)).toHaveLength(2);
  expect(held.positions()).toBe(before);
  expect(held.edges().newer).toBe(true);
  expect(screen.queryByText("이 회차에 도구가 알린 편집이 없습니다.")).toBeNull();
  await act(async () => wire.fail(rpc));
  expect(screen.queryByText("이 회차에 도구가 알린 편집이 없습니다.")).toBeNull();
  await userEvent.click(button("다시 시도"));
  await act(async () => wire.reply(rpc, { ...turn, files: [{ path: "one.ts", steps: [step] }] }));
  await screen.findByText("one.ts");
});

test("a failed replacement hides both empty verdicts and labels the last successful rows", async () => {
  const wire = await mountTab();
  const show = (turn?: string) =>
    act(async () => wire.show(<TurnChanges id="c" turn={turn} visit={() => {}} all={() => {}} />));
  await show();
  await act(async () => wire.reply(rpc, { ...turn, turn: null, previous: null }));
  await screen.findByText("아직 답변이 없습니다.");
  await wire.become({ turn: { id: "last", startedMs: 1000, by: "user" } });
  await act(async () => wire.fail(rpc));
  expect(screen.queryByText("아직 답변이 없습니다.")).toBeNull();
  await userEvent.click(button("다시 시도"));
  await act(async () => wire.reply(rpc, { ...turn, files: [{ path: "one.ts", steps: [step] }] }));
  await show("first");
  await act(async () => wire.fail(rpc));
  expect(screen.getByText("one.ts")).toBeVisible();
  expect(screen.getByText("마지막으로 읽은 내용입니다.")).toBeVisible();
  await userEvent.click(button("다시 시도"));
  await act(async () => wire.reply(rpc, { ...turn, turn: "first" }));
  expect(screen.queryByText("마지막으로 읽은 내용입니다.")).toBeNull();
  expect(screen.queryByText("one.ts")).toBeNull();
  expect(screen.getByText("이 회차에 도구가 알린 편집이 없습니다.")).toBeVisible();
});

test("deleted and outside paths explain why the file cannot be opened", async () => {
  const wire = await mount();
  await userEvent.click(tab("변경"));
  await userEvent.click(button("이번 회차"));
  await act(async () =>
    wire.reply(rpc, {
      ...turn,
      files: [
        { path: "gone", steps: [{ ...step, change: { type: "delete" }, diff: "" }] },
        { path: "../other", steps: [{ ...step, position: 3, diff: "" }] },
      ],
    }),
  );
  const actions = screen.getAllByRole("button", { name: "파일 보기" });
  expect(actions).toHaveLength(2);
  expect(actions[0]).toHaveAccessibleDescription("삭제한 파일입니다.");
  expect(actions[1]).toHaveAccessibleDescription("작업 폴더 안의 파일인지 확인할 수 없습니다.");
  for (const action of actions) {
    expect(action).toHaveAttribute("aria-disabled", "true");
    await userEvent.click(action);
  }
  expect(tab("변경")).toHaveAttribute("aria-selected", "true");
  expect(wire.requests("folders.open")).toHaveLength(0);
});
