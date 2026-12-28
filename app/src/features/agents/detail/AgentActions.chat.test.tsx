import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { ProjectWire } from "../../projects/test-wire";
import { contentKey } from "../chat/content";
import { useQueueEdits } from "../chat/queueEditing";
import { returning } from "../chat/submission";
import { fakeClock } from "../chat/test-layout";
import type { AgentTask } from "../model";
import { chatTask, conversation, task } from "../test-fixtures";
import { AgentActions } from "./AgentActions";
import { useDrafts } from "./drafts";

let later: ReturnType<typeof fakeClock>["later"];
beforeEach(() => {
  useDrafts.setState({ text: {}, revisions: {} });
  ({ later } = fakeClock());
});
afterEach(cleanup);

const worktree = (process: "on" | "off" = "on"): AgentTask => ({
  ...chatTask("a1"),
  chat: { ...chatTask("a1").chat, process },
});
const inPlace: AgentTask = {
  ...chatTask("a1"),
  location: "managed",
  projectId: null,
  baseBranch: null,
  branch: null,
  worktreePath: null,
};
const changes = { base: "main", ahead: 1, behind: 0, headOid: "h1", baseOid: "b1", prefix: "", files: [] };
const busy = { state: "s1", turn: false, items: ["sleep 300"], total: 1, known: true };

async function show(item: AgentTask, owned: { files: string[] } | null = null) {
  const wire = new ProjectWire({ trustNotRequired: true });
  const instruct = vi.fn();
  render(
    <TooltipProvider>
      <RpcProvider client={wire.client}>
        <AgentActions task={item} sessionAlive={false} onInstruct={instruct} />
      </RpcProvider>
    </TooltipProvider>,
  );
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  if (item.worktreePath) {
    await waitFor(() => expect(wire.requests("agents.rebase_status")).toHaveLength(1));
    await act(async () => wire.reply("agents.rebase_status", { owned: !!owned, files: owned?.files ?? [] }));
  }
  return { wire, instruct };
}
const refuse = (wire: ProjectWire, method: string, code: string, detail?: unknown) =>
  act(async () => wire.deliver({ type: "response", id: wire.request(method, -1).id, error: { code, detail } }));
const sent = async (wire: ProjectWire, method: string, count: number) => {
  await waitFor(() => expect(wire.requests(method)).toHaveLength(count));
  return wire.request(method, -1).params;
};
async function fromMenu(name: string) {
  await userEvent.click(screen.getByRole("button", { name: "더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name }));
}
async function review(wire: ProjectWire) {
  await fromMenu("폐기");
  await waitFor(() => expect(wire.requests("agents.discard_check")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.discard_check", { headOid: "h1", unmergedCommits: 0, dirtyFiles: 0, fingerprint: "f" }),
  );
  await userEvent.click(await screen.findByRole("button", { name: "작업 폴더와 브랜치 삭제" }));
}

test("a conversation has no button that needs a terminal", async () => {
  for (const state of ["waiting", "idle", "review"] as const) {
    await show({ ...worktree("off"), state });
    for (const name of ["재개", "터미널에서 응답", "이어서 지시"])
      expect(screen.queryByRole("button", { name })).toBeNull();
    expect(screen.queryByText("터미널에서 선택하거나 응답해 주세요.")).toBeNull();
    cleanup();
  }
});

test("a discard asks what still runs and repeats the reviewed request", async () => {
  const { wire } = await show(worktree());
  await review(wire);
  const expected = { id: "a1", expect: { headOid: "h1", unmergedCommits: 0, discardFingerprint: "f" } };
  expect(await sent(wire, "agents.discard", 1)).toEqual(expected);
  await refuse(wire, "agents.discard", "agents.work_running", busy);
  const asking = await screen.findByRole("dialog", { name: "아직 실행 중인 작업이 있습니다" });
  expect(within(asking).getByText("sleep 300")).toBeInTheDocument();
  await later();
  await userEvent.click(within(asking).getByRole("button", { name: "모두 끝내고 폐기" }));
  expect(await sent(wire, "agents.discard", 2)).toEqual({ ...expected, stopRunning: true, confirmed: "s1" });
  await act(async () => wire.reply("agents.discard", { ...worktree("off"), state: "closed" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

test("cancelling what still runs keeps the confirmation", async () => {
  const { wire } = await show(worktree());
  await review(wire);
  await sent(wire, "agents.discard", 1);
  await refuse(wire, "agents.discard", "agents.work_running", busy);
  const asking = await screen.findByRole("dialog", { name: "아직 실행 중인 작업이 있습니다" });
  await userEvent.click(within(asking).getByRole("button", { name: "취소" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "작업 폴더와 브랜치 삭제" })).toBeEnabled());
  expect(wire.requests("agents.discard")).toHaveLength(1);
  expect(screen.queryByRole("alert")).toBeNull();
});

async function confirmEnd(wire: ProjectWire, dialog: HTMLElement) {
  const button = within(dialog).getByRole("button", { name: "세션 끝내기" });
  await sent(wire, "agents.conversation", 1);
  expect(button).toBeDisabled();
  await act(async () => wire.reply("agents.conversation", conversation("a1")));
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
}

test("ending a conversation sends no confirmation first", async () => {
  const { wire } = await show(inPlace);
  await fromMenu("세션 끝내기");
  const confirm = await screen.findByRole("dialog", { name: "세션 끝내기 · 작업 a1" });
  expect(confirm).toHaveAccessibleDescription(
    "이 대화를 끝냅니다. 답변 중이거나 도구가 실행해 둔 프로그램이 남아 있으면 먼저 보여 주고 다시 묻습니다. 끝낸 뒤에는 이 대화에 지시할 수 없습니다. 폴더와 파일은 그대로 남습니다: /fixture/worktree",
  );
  await confirmEnd(wire, confirm);
  expect(await sent(wire, "agents.close", 1)).toEqual({ id: "a1", stopRunning: false });
  await refuse(wire, "agents.close", "agents.work_running", busy);
  const asking = await screen.findByRole("dialog", { name: "아직 실행 중인 작업이 있습니다" });
  await later();
  await userEvent.click(within(asking).getByRole("button", { name: "모두 끝내고 세션 끝내기" }));
  expect(await sent(wire, "agents.close", 2)).toEqual({ id: "a1", stopRunning: true, confirmed: "s1" });
});

test("a conversation keeps the missing Git confirmation when asked about running work", async () => {
  const { wire } = await show(worktree());
  await fromMenu("폐기");
  await sent(wire, "agents.discard_check", 1);
  await refuse(wire, "agents.discard_check", "agents.no_base_branch");
  const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 작업 a1" });
  await confirmEnd(wire, dialog);
  const request = { id: "a1", missingGit: true };
  expect(await sent(wire, "agents.close", 1)).toEqual({ ...request, stopRunning: false });
  await refuse(wire, "agents.close", "agents.work_running", busy);
  const asking = await screen.findByRole("dialog", { name: "아직 실행 중인 작업이 있습니다" });
  await later();
  await userEvent.click(within(asking).getByRole("button", { name: "모두 끝내고 세션 끝내기" }));
  expect(await sent(wire, "agents.close", 2)).toEqual({ ...request, stopRunning: true, confirmed: "s1" });
  expect(wire.requests("agents.discard")).toHaveLength(0);
});

test("ending a conversation tells of the reserved instructions that will not go out", async () => {
  await show({ ...inPlace, chat: { ...inPlace.chat!, waiting: 2 } });
  await fromMenu("세션 끝내기");
  const confirm = await screen.findByRole("dialog", { name: "세션 끝내기 · 작업 a1" });
  expect(confirm).toHaveAccessibleDescription(/지시할 수 없습니다\. 예약한 지시 2개는 보내지 않습니다\. 폴더와 파일은/);
});

test("a command-line task sends its merge without a confirmation of running work", async () => {
  const { wire } = await show({ ...task("a1", "review"), toolExited: true });
  await userEvent.click(screen.getByRole("button", { name: "병합" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "병합 커밋으로 기록 유지" }));
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  await act(async () => wire.reply("agents.changes", changes));
  await userEvent.click(await screen.findByRole("button", { name: "main에 병합 · 커밋 기록 유지" }));
  expect(await sent(wire, "agents.merge", 1)).not.toHaveProperty("stopRunning");
});

test("a rebase names what it does to a conversation and asks what still runs", async () => {
  const { wire } = await show(worktree());
  await userEvent.click(screen.getByRole("button", { name: "기준 반영" }));
  const confirm = await screen.findByRole("dialog", { name: "기준 반영 · 작업 a1" });
  expect(confirm).toHaveAccessibleDescription(
    "에이전트 도구를 멈추고 브랜치를 기준 위로 옮깁니다. 옮긴 뒤 지시를 보내면 이 대화를 이어서 엽니다.",
  );
  await userEvent.click(within(confirm).getByRole("button", { name: "기준 반영" }));
  expect(await sent(wire, "agents.rebase", 1)).toEqual({ id: "a1" });
  await refuse(wire, "agents.rebase", "agents.work_running", busy);
  const asking = await screen.findByRole("dialog", { name: "아직 실행 중인 작업이 있습니다" });
  await userEvent.click(within(asking).getByRole("button", { name: "취소" }));
  expect(await screen.findByRole("dialog", { name: "기준 반영 · 작업 a1" })).toBeInTheDocument();
  expect(wire.requests("agents.rebase")).toHaveLength(1);
});

test("a conflict of a conversation is written into the draft, also with the tool off", async () => {
  const { wire, instruct } = await show(worktree("off"), { files: ["a.txt"] });
  expect(await screen.findByText(/에이전트를 정지했습니다. \[해결 지시 작성\]으로 맡기거나/)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "해결 지시 보내기" })).toBeNull();
  const write = screen.getByRole("button", { name: "해결 지시 작성" });
  await userEvent.click(write);
  await userEvent.click(write);
  const text =
    "기준 브랜치 위로 rebase하다 충돌이 났습니다. 충돌 파일: a.txt. 충돌을 해결하고 git rebase --continue까지 마쳐 주세요.";
  expect(useDrafts.getState().text.a1).toBe(text);
  expect(instruct).toHaveBeenCalled();
  expect(wire.requests("agents.send")).toHaveLength(0);
});

test("a discard that must be reviewed again closes the question about running work", async () => {
  const { wire } = await show(worktree());
  await review(wire);
  await sent(wire, "agents.discard", 1);
  await refuse(wire, "agents.discard", "agents.work_running", busy);
  const yes = await screen.findByRole("button", { name: "모두 끝내고 폐기" });
  await later();
  await userEvent.click(yes);
  await sent(wire, "agents.discard", 2);
  await refuse(wire, "agents.discard", "agents.state_changed", { head: "h2", base: "b", unmerged: 0 });
  await waitFor(() => expect(screen.queryByRole("button", { name: "모두 끝내고 폐기" })).toBeNull());
  await waitFor(() => expect(wire.requests("agents.discard_check")).toHaveLength(2));
});

const merge = async (wire: ProjectWire) => {
  await userEvent.click(screen.getByRole("button", { name: "병합" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: "병합 커밋으로 기록 유지" }));
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  await act(async () => wire.reply("agents.changes", changes));
  await userEvent.click(await screen.findByRole("button", { name: "main에 병합 · 커밋 기록 유지" }));
};
const pullRequest = async (wire: ProjectWire) => {
  await userEvent.click(screen.getByRole("button", { name: "PR 만들기" }));
  await waitFor(() => expect(wire.requests("agents.commits")).toHaveLength(1));
  await act(async () => wire.reply("agents.commits", { items: [] }));
  await userEvent.click(await screen.findByRole("button", { name: "내용 확인" }));
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  await act(async () => wire.reply("agents.changes", changes));
  const confirm = await screen.findByRole("dialog", { name: "PR 만들기 · 작업 a1" });
  await userEvent.click(within(confirm).getByRole("button", { name: "PR 만들기" }));
};
const rebase = async () => {
  await userEvent.click(screen.getByRole("button", { name: "기준 반영" }));
  const confirm = await screen.findByRole("dialog", { name: "기준 반영 · 작업 a1" });
  await userEvent.click(within(confirm).getByRole("button", { name: "기준 반영" }));
};

const reviewed = async (wire: ProjectWire) => {
  await fromMenu("폐기");
  await waitFor(() => expect(wire.requests("agents.discard_check")).toHaveLength(1));
  const clean = { headOid: "h1", unmergedCommits: 0, dirtyFiles: 0, fingerprint: "f" };
  await act(async () => wire.reply("agents.discard_check", clean));
};
test.each([
  ["폐기", "작업 폴더와 브랜치 삭제", reviewed, /브랜치를 지웁니다\.(.*) HEAD h1$/],
  ["병합", "main에 병합 · 커밋 기록 유지", merge, /지시할 수 없습니다\.(.*)$/],
  ["PR 만들기", "PR 만들기", pullRequest, /지시할 수 없습니다\.(.*)$/],
  [
    "세션 끝내기",
    "세션 끝내기",
    async () => fromMenu("세션 끝내기"),
    /지시할 수 없습니다\.(.*) 폴더와 파일은/,
    inPlace,
  ],
] as const)("[%s] tells of what goes with the list", async (_name, title, open, place, item = worktree()) => {
  const edit = (text: string) =>
    useQueueEdits.setState({
      edits: { a1: { instruction: "i", original: contentKey({ type: "text", text: "글" }), text } },
    });
  const UNSURE = " 전달을 확인하지 못한 지시는 목록에서 사라집니다.";
  const all: [Partial<NonNullable<AgentTask["chat"]>>, string, () => void][] = [
    [{ waiting: 2 }, " 예약한 지시 2개는 보내지 않습니다.", () => {}],
    [{ unknown: true }, UNSURE, () => {}],
    // One whose answer was lost, or that was taken back without one.
    [{}, UNSURE, () => returning("a1", "i", "글")],
    [{}, " 고치던 예약의 글은 사라집니다.", () => edit("고친 글")],
    [
      { waiting: 1, unknown: true },
      ` 예약한 지시 1개는 보내지 않습니다.${UNSURE} 고치던 예약의 글은 사라집니다.`,
      () => edit("고친 글"),
    ],
    [{}, "", () => edit("글")],
    [{}, "", () => {}],
  ];
  for (const [chat, said, prepare] of all) {
    localStorage.clear();
    useQueueEdits.setState({ edits: {} });
    prepare();
    const { wire } = await show({ ...item, chat: { ...item.chat!, ...chat } });
    await open(wire);
    const dialog = await screen.findByRole("dialog", { name: `${title} · 작업 a1` });
    const words = document.getElementById(dialog.getAttribute("aria-describedby")!)!.textContent!;
    expect(words.match(place)?.[1]).toBe(said);
    cleanup();
  }
});

test.each([
  ["agents.merge", "병합", merge],
  ["agents.pr", "PR 만들기", pullRequest],
  ["agents.rebase", "기준 반영", rebase],
])("the confirmed repeat of %s carries what was confirmed", async (method, verb, press) => {
  const { wire } = await show(worktree());
  await press(wire);
  const first = (await sent(wire, method, 1)) as object;
  expect(first).not.toHaveProperty("stopRunning");
  await refuse(wire, method, "agents.work_running", busy);
  const yes = await screen.findByRole("button", { name: `모두 끝내고 ${verb}` });
  await later();
  await userEvent.click(yes);
  expect(await sent(wire, method, 2)).toEqual({ ...first, stopRunning: true, confirmed: "s1" });
});

test("a preparing worktree conversation offers a non-destructive end instead of discard", async () => {
  const item = chatTask("a1", "preparing");
  const { wire } = await show({ ...item, chat: { ...item.chat, generation: 0, process: "starting", waiting: 1 } });
  await userEvent.click(screen.getByRole("button", { name: "더 보기" }));
  expect(screen.queryByRole("menuitem", { name: "폐기" })).toBeNull();
  await userEvent.click(await screen.findByRole("menuitem", { name: "세션 끝내기" }));
  const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 작업 a1" });
  expect(dialog).toHaveAccessibleDescription(/시작을 취소합니다.*작업 폴더.*agent\/a1 브랜치.*남습니다/);
  expect(dialog).not.toHaveAccessibleDescription(/폴더가 없습니다|디스크/);
  await confirmEnd(wire, dialog);
  expect(await sent(wire, "agents.close", 1)).toEqual({ id: "a1", stopRunning: false });
  await act(async () => wire.reply("agents.close", { ...item, state: "closed", closedHow: "ended" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(wire.requests("agents.discard_check")).toHaveLength(0);
  expect(wire.requests("agents.discard")).toHaveLength(0);
});

test("ending a conversation before launch explains cancellation", async () => {
  const { wire } = await show({
    ...inPlace,
    state: "preparing",
    chat: { ...inPlace.chat!, generation: 0, process: "starting", waiting: 1 },
  });
  await fromMenu("세션 끝내기");
  const dialog = await screen.findByRole("dialog", { name: "세션 끝내기 · 작업 a1" });
  expect(dialog).toHaveAccessibleDescription(/아직 지시를 보내지 않았다면 시작을 취소합니다/);
  await confirmEnd(wire, dialog);
  expect(await sent(wire, "agents.close", 1)).toEqual({ id: "a1", stopRunning: false });
});
