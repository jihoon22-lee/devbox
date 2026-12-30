import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { AgentHistoryEntry, PastTask } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useCurrentProject } from "../../projects/store";
import { useSettingsUi } from "../../settings/open";
import { AgentDataProvider } from "../AgentData";
import { sizedList } from "../chat/testing";
import { draftOf, useDrafts } from "../detail/drafts";
import type { AgentTask } from "../model";
import { chatTask, profiles, task } from "../test-fixtures";
import { AutoWire, renderAgents, settle } from "../test-panes";
import { DeleteHistory } from "./DeleteHistory";
import { useDeleted } from "./deleted";
import { entry, historyOf, page } from "./test-history";

vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => <div /> }));

beforeEach(() => {
  useDeleted.setState(new Set<string>(), true);
  resetWorkbench();
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {} });
  useCurrentProject.setState({ id: undefined, unlinked: false });
  useSettingsUi.setState({ tab: "general" });
  sizedList({ width: 800, height: 300, row: 54 });
});
afterEach(() => {
  cleanup();
  window.name = "";
});

const GOES =
  "지워지는 것: 제목, 지시와 답, 보낸 그림, 닫을 때 저장한 변경 내용, 찾기 결과, 쓰던 초안, 에이전트 알림. 되돌릴 수 없습니다.";
const BACKUP = "앞서 만든 Devbox 백업에는 이 기록이 그대로 있습니다.";
const RUNS = "[실행]의 기록";
const LEFT = "지우면 이 작업 폴더와 브랜치를 앱에서 정리할 수 없습니다. 먼저 정리하는 것이 좋습니다.";

const linked = (leaves: Partial<PastTask["leaves"]> = {}, over: Partial<PastTask> = {}): PastTask => ({
  carryOn: { state: "ready", alone: false },
  before: null,
  after: [],
  leaves: { folder: null, branch: null, record: null, cleanup: false, ...leaves },
  ...over,
});

const dialog = () => screen.getByRole("dialog");
const button = (name: string) => within(dialog()).getByRole("button", { name });
const locked = (name: string) => button(name).getAttribute("aria-disabled") === "true";
const stays = () =>
  within(within(dialog()).getByRole("list", { name: "남는 것" }))
    .getAllByRole("listitem")
    .map((item) => item.textContent);

async function ask(items: AgentHistoryEntry[], answers: Record<string, PastTask> = {}) {
  const wire = new AutoWire();
  wire.handlers["agents.profiles"] = () => ({ items: profiles });
  if (Object.keys(answers).length) wire.handlers["agents.past"] = ({ id }) => answers[id as string];
  const onClose = vi.fn();
  const onDeleted = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <DeleteHistory items={items} onClose={onClose} onDeleted={onDeleted} />
      </AgentDataProvider>
    </RpcProvider>,
  );
  await settle();
  return { wire, onClose, onDeleted, sent: () => wire.requests("agents.history_delete") };
}

test("the_question_names_what_stays", async () => {
  const full = await ask([entry("1", { title: "<b>고친</b>\n것\u202e", profile: "codex" })], {
    "1": linked({ folder: "/fixture/wt\u202e1", branch: "agent/1", record: "/fixture/.codex/1.jsonl" }),
  });
  await waitFor(() => expect(locked("기록 지우기")).toBe(false));
  expect(dialog()).toHaveAccessibleName("이 기록을 지울까요? — <b>고친</b> 것\\u{202e}");
  expect(within(dialog()).getByText(GOES)).toBeInTheDocument();
  expect(within(dialog()).getByText(BACKUP)).toBeInTheDocument();
  expect(stays()).toEqual([
    "작업 폴더 /fixture/wt\\u{202e}1",
    "브랜치 agent/1",
    "Codex가 가진 대화 기록(/fixture/.codex/1.jsonl)",
    RUNS,
  ]);
  expect(button("취소")).toHaveFocus();
  expect(full.wire.request("agents.past").params).toEqual({ id: "1" });
  cleanup();

  // Without a folder, a branch and a known file of the tool only what may be there is said.
  await ask([entry("2")], { "2": linked() });
  await waitFor(() => expect(locked("기록 지우기")).toBe(false));
  expect(stays()).toEqual(["Claude Code가 가진 대화 기록", RUNS]);
  cleanup();

  // The tool has none.
  await ask([entry("3")], { "3": linked({}, { carryOn: { state: "no", reason: "recordGone" } }) });
  await waitFor(() => expect(locked("기록 지우기")).toBe(false));
  expect(stays()).toEqual([RUNS]);
});

test("an imported conversation is only let go of", async () => {
  const { sent, wire } = await ask([entry("1", { closedHow: "imported" as never, title: "가져온 것" })], {
    "1": linked({ folder: "/fixture/a" }),
  });
  await waitFor(() => expect(locked("연결 해제")).toBe(false));
  expect(dialog()).toHaveAccessibleName("이 대화의 연결을 해제할까요? — 가져온 것");
  expect(stays()).toEqual(["Claude Code의 원래 대화는 그대로 남습니다.", "작업 폴더 /fixture/a", RUNS]);
  expect(within(dialog()).getByText(BACKUP)).toBeInTheDocument();
  fireEvent.click(button("연결 해제"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  expect(wire.request("agents.history_delete").params).toEqual({ ids: ["1"] });
});

test("nothing is deleted before it is known what stays", async () => {
  const { wire, sent, onClose, onDeleted } = await ask([entry("1")]);
  expect(within(dialog()).getByText("남는 것을 확인하는 중…")).toBeInTheDocument();
  expect(button("기록 지우기")).toHaveAccessibleDescription("남는 것을 확인하는 중…");
  expect(button("기록 지우기")).not.toBeDisabled();
  fireEvent.click(button("기록 지우기"));
  await act(async () => wire.fail("agents.past"));
  expect(await within(dialog()).findByRole("alert")).toHaveTextContent("예상하지 못한 문제가 생겼습니다.");
  fireEvent.click(button("기록 지우기"));
  await settle();
  expect(sent()).toHaveLength(0);
  fireEvent.click(button("다시 시도"));
  await waitFor(() => expect(wire.requests("agents.past")).toHaveLength(2));
  await act(async () => wire.reply("agents.past", linked({ branch: "agent/1" })));
  await waitFor(() => expect(locked("기록 지우기")).toBe(false));
  expect(within(dialog()).queryByRole("alert")).toBeNull();
  expect(stays()).toContain("브랜치 agent/1");
  useDrafts.getState().set("1", "쓰던 글");
  fireEvent.click(button("기록 지우기"));
  // Twice pressed is once asked, and the question stays until its answer.
  fireEvent.click(button("지우는 중…"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  fireEvent.keyDown(dialog(), { key: "Escape" });
  fireEvent.click(button("취소"));
  expect(onClose).not.toHaveBeenCalled();
  expect(sent()).toHaveLength(1);
  expect(sent()[0]!.clientRequestId).toEqual(expect.any(String));
  expect(draftOf("1").text).toBe("쓰던 글");
  await act(async () => wire.reply("agents.history_delete", { deleted: ["1"], kept: [] }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
  expect(onDeleted).toHaveBeenCalledExactlyOnceWith(["1"]);
  expect(draftOf("1").text).toBe("");
});

const before = (first: Element, second: Element) =>
  (first.compareDocumentPosition(second) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0;

test("a_cleanup_that_is_left_is_said_first", async () => {
  const left = { "1": linked({ folder: "/fixture/wt", branch: "agent/1", cleanup: true }) };
  const row = entry("1", { location: "worktree", projectId: "b" });
  const one = await ask([row], left);
  const warning = await within(dialog()).findByText(LEFT);
  expect(warning.className).toMatch(/problem/);
  expect(before(warning, within(dialog()).getByText(GOES))).toBe(true);
  fireEvent.click(button("정리하러 가기"));
  expect(useSettingsUi.getState().tab).toBe("agents");
  expect(useCurrentProject.getState().id).toBe("b");
  expect(one.onClose).toHaveBeenCalledOnce();
  expect(one.sent()).toHaveLength(0);
  cleanup();

  // A window of its own has no settings.
  window.name = "popout-agent-1";
  await ask([row], left);
  await within(dialog()).findByText(LEFT);
  expect(within(dialog()).queryByRole("button", { name: "정리하러 가기" })).toBeNull();
});

test("cleanup can still be lost when only a branch remains", async () => {
  const row = entry("1", { location: "worktree", projectId: "b" });
  await ask([row], { "1": linked({ branch: "agent/1", cleanup: true }) });
  await within(dialog()).findByText("지우면 이 브랜치를 앱에서 정리할 수 없습니다. 먼저 정리하는 것이 좋습니다.");
  expect(stays()).toContain("브랜치 agent/1");
  expect(button("정리하러 가기")).toBeVisible();
});

test("of several, those with a cleanup left are counted first", async () => {
  const rows = [
    entry("1", { location: "worktree" }),
    entry("2", { location: "worktree" }),
    entry("3"),
    entry("4", { location: "worktree", closedHow: "archived" }),
    entry("5", { location: "worktree" }),
    entry("6", { location: "worktree" }),
  ];
  const { wire } = await ask(rows);
  expect(dialog()).toHaveAccessibleName("6개의 기록을 지울까요?");
  // Only those that can have a work folder of Devbox.
  const asked = () => wire.requests("agents.past").map(({ params }) => (params as { id: string }).id);
  expect(asked()).toEqual(["1", "2", "5", "6"]);
  expect(within(dialog()).getByText("정리가 남은 작업을 확인하는 중… 0 / 4")).toBeInTheDocument();
  expect(locked("기록 지우기")).toBe(true);
  const answer = (index: number, over: object) =>
    act(async () => wire.deliver({ type: "response", id: wire.requests("agents.past")[index]!.id, ...over }));
  await answer(0, { result: linked({ cleanup: true }) });
  await answer(1, { result: linked() });
  await answer(2, { error: { code: "agents.not_found" } });
  expect(within(dialog()).getByText("정리가 남은 작업을 확인하는 중… 3 / 4")).toBeInTheDocument();
  await answer(3, { error: { code: "internal" } });
  const warning = within(dialog()).getByText(/^작업 폴더나 브랜치 정리가 남은 작업이 1개 있습니다\./);
  expect(warning).toHaveTextContent("먼저 정리하는 것이 좋습니다.");
  expect(before(warning, within(dialog()).getByText(GOES))).toBe(true);
  expect(stays()).toEqual(["작업 폴더", "브랜치", "도구가 가진 대화 기록", RUNS]);
  // One that could not be read is said, and read again on request.
  expect(within(dialog()).getByRole("alert")).toHaveTextContent(
    "1개는 작업 폴더나 브랜치 정리가 남았는지 확인하지 못했습니다.",
  );
  expect(locked("기록 5개 지우기")).toBe(false);
  fireEvent.click(button("다시 확인"));
  await waitFor(() => expect(asked()).toEqual(["1", "2", "5", "6", "6"]));
  await answer(4, { result: linked({ cleanup: true }) });
  expect(within(dialog()).getByText(/^작업 폴더나 브랜치 정리가 남은 작업이 2개 있습니다\./)).toBeInTheDocument();
  expect(within(dialog()).queryByRole("alert")).toBeNull();
  expect(locked("기록 6개 지우기")).toBe(false);
  fireEvent.click(button("기록 6개 지우기"));
  await waitFor(() => expect(wire.requests("agents.history_delete")).toHaveLength(1));
  expect(wire.request("agents.history_delete").params).toMatchObject({ confirmedCleanup: ["1", "6"] });
});

test("pressing delete leaves out unread checks and sends only the warnings shown", async () => {
  const { wire, sent, onDeleted } = await ask([
    entry("a", { location: "worktree" }),
    entry("b", { location: "worktree" }),
    entry("c"),
  ]);
  await act(async () =>
    wire.deliver({ type: "response", id: wire.request("agents.past").id, result: linked({ cleanup: true }) }),
  );
  await act(async () => wire.fail("agents.past"));
  const send = within(dialog()).getByRole("button", { name: /기록.*지우기/ });
  fireEvent.click(send);
  await waitFor(() => expect(sent()).toHaveLength(1));
  expect(sent()[0]!.params).toEqual({ ids: ["a", "c"], confirmedCleanup: ["a"] });
  await act(async () => wire.reply("agents.history_delete", { deleted: ["a", "c"], kept: [] }));
  await waitFor(() => expect(onDeleted).toHaveBeenCalledWith(["a", "c"]));
});

test("all unread leaves nothing to delete until checked again", async () => {
  const { wire, sent } = await ask([entry("a", { location: "worktree" }), entry("b", { location: "worktree" })]);
  for (const request of wire.requests("agents.past")) {
    await act(async () => wire.deliver({ type: "response", id: request.id, error: { code: "internal" } }));
  }
  expect(within(dialog()).getByRole("alert")).toHaveTextContent(/2개는.*제외/);
  expect(locked("기록 0개 지우기")).toBe(true);
  fireEvent.click(button("기록 0개 지우기"));
  expect(sent()).toHaveLength(0);
});

test("a newly available cleanup needs a warning before retry", async () => {
  const { wire, sent } = await ask([entry("a", { location: "worktree" })]);
  await act(async () => wire.reply("agents.past", linked()));
  await waitFor(() => expect(locked("기록 지우기")).toBe(false));
  fireEvent.click(button("기록 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.history_delete", { deleted: [], kept: [{ id: "a", reason: "cleanupUnconfirmed" }] }),
  );
  await within(dialog()).findByText(/작업 폴더나 브랜치 정리가 남아/);
  fireEvent.click(button("다시 시도"));
  await waitFor(() => expect(wire.requests("agents.past")).toHaveLength(2));
  await act(async () => wire.reply("agents.past", linked({ cleanup: true })));
  await within(dialog()).findByText(LEFT);
  expect(sent()).toHaveLength(1);
  fireEvent.click(button("기록 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(2));
  expect(sent()[1]!.params).toEqual({ ids: ["a"], confirmedCleanup: ["a"] });
});

test("a_kept_record_says_why", async () => {
  const { wire, sent } = await ask([entry("parent"), entry("child")]);
  fireEvent.click(button("기록 2개 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.history_delete", {
      deleted: [],
      kept: [
        { id: "parent", reason: "children" },
        { id: "child", reason: "result" },
      ],
    }),
  );
  const said = within(dialog());
  expect(await said.findByText("1개: 실행 중인 맡긴 작업이 있습니다.")).toBeInTheDocument();
  expect(said.getByText("1개: 맡긴 대화가 아직 결과를 받지 않았습니다.")).toBeInTheDocument();
});

test("why some stayed is said with their number, and only what is deleted loses its draft", async () => {
  const ids = ["gone", "o1", "o2", "e", "c", "m"];
  for (const id of ids) useDrafts.getState().set(id, `${id} 글`);
  const { wire, onClose, onDeleted, sent } = await ask(ids.map((id) => entry(id)));
  fireEvent.click(button("기록 6개 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.history_delete", {
      deleted: ["gone"],
      kept: [
        { id: "o1", reason: "open" },
        { id: "o2", reason: "open" },
        { id: "e", reason: "ending" },
        { id: "c", reason: "cleaning" },
        { id: "m", reason: "missing" },
      ],
    }),
  );
  const said = within(dialog());
  expect(await said.findByText("2개를 지웠습니다. 4개는 지우지 못했습니다.")).toBeInTheDocument();
  expect(said.getAllByRole("listitem").map((item) => item.textContent)).toEqual([
    "2개: 아직 열려 있어 지우지 않았습니다.",
    "1개: 도구를 끝내는 중입니다. 잠시 뒤 다시 하세요.",
    "1개: 작업 폴더 정리가 끝나지 않았습니다.",
  ]);
  // One the daemon does not know counts as deleted, but it may be another Devbox's: its draft stays.
  expect(onDeleted).toHaveBeenCalledExactlyOnceWith(["gone", "m"]);
  expect(ids.map((id) => draftOf(id).text)).toEqual(["", "o1 글", "o2 글", "e 글", "c 글", "m 글"]);
  expect(onClose).not.toHaveBeenCalled();
  fireEvent.click(button("다시 시도"));
  await waitFor(() => expect(sent()).toHaveLength(2));
  expect(sent()[1]!.params).toEqual({ ids: ["o1", "o2", "e", "c"] });
  await act(async () => wire.reply("agents.history_delete", { deleted: ["o1", "o2", "e", "c"], kept: [] }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
});

const check = (name: string) => screen.getByRole<HTMLInputElement>("checkbox", { name: new RegExp(`^${name} 선택 ·`) });
const region = () => screen.getByRole("region", { name: "지난 대화" });
async function openHistory(rows: AgentHistoryEntry[]) {
  const { wire } = await renderAgents([]);
  await act(async () => void openTarget({ kind: "page", name: "agents-history" }));
  await screen.findByRole("region", { name: "지난 대화" });
  const history = historyOf(wire);
  await history.asked(1);
  await history.reply(page(rows));
  return { ...history, wire, sent: () => wire.requests("agents.history_delete") };
}
test("stale results cannot be selected or deleted while a new filter is outstanding", async () => {
  const { asked, reply } = await openHistory([entry("a"), entry("b")]);
  const bar = within(region());
  const boxes = () => bar.getAllByRole("checkbox");
  fireEvent.click(boxes()[0]!);
  const query = "가".repeat(200);
  fireEvent.change(bar.getByRole("searchbox"), { target: { value: query + "나" } });
  expect(boxes()[0]).toBeDisabled();
  expect(bar.getByRole("button", { name: "보이는 것 모두 고르기" })).toHaveAttribute("aria-disabled", "true");
  await asked(2);
  expect(bar.getByRole("status")).toHaveTextContent(query);
  fireEvent.click(bar.getByRole("button", { name: "기록 지우기" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  await reply(page([entry("a"), entry("b")]));
  expect(boxes()[0]).not.toBeChecked();
  expect(boxes()[0]).toHaveAccessibleName(/선택.*월/);
});

const ids = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => `r${from + i}`);

test("many_are_sent_in_parts", async () => {
  const { wire, sent, say, asked, reply } = await openHistory(ids(0, 450).map((id) => entry(id)));
  const bar = within(region());
  expect(bar.getByRole("button", { name: "기록 지우기" })).toHaveAttribute("aria-disabled", "true");
  await userEvent.click(bar.getByRole("button", { name: "보이는 것 모두 고르기" }));
  expect(bar.getByText("450개 선택")).toBeInTheDocument();
  await userEvent.click(bar.getByRole("button", { name: "기록 지우기" }));
  expect(dialog()).toHaveAccessibleName("450개의 기록을 지울까요?");
  expect(dialog()).toHaveTextContent("선택한 범위 · 모든 위치");
  await userEvent.click(button("기록 450개 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  expect(within(dialog()).getByRole("status")).toHaveTextContent("지우는 중… 0 / 450");
  await act(async () => wire.reply("agents.history_delete", { deleted: ids(0, 200), kept: [] }));
  await waitFor(() => expect(sent()).toHaveLength(2));
  expect(within(dialog()).getByRole("status")).toHaveTextContent("지우는 중… 200 / 450");
  await act(async () => wire.fail("agents.history_delete"));
  // Some of the part may be gone: the daemon says which.
  await waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(1));
  expect(wire.request("agents.deleted").params).toEqual({ ids: ids(200, 400) });
  await act(async () => wire.reply("agents.deleted", { ids: [] }));
  expect(await within(dialog()).findByText("200개를 지웠습니다. 250개는 지우지 못했습니다.")).toBeInTheDocument();
  expect(within(dialog()).getByRole("alert")).toHaveTextContent("예상하지 못한 문제가 생겼습니다.");
  await userEvent.click(button("닫기"));
  await say("agents.history_deleted");
  await asked(2);
  await reply(page(ids(200, 450).map((id) => entry(id))));
  expect(bar.getByText("250개 선택")).toBeInTheDocument();
  expect(check("지난 작업 r200").checked).toBe(true);
  // The next try is sent in the same way.
  await userEvent.click(bar.getByRole("button", { name: "기록 지우기" }));
  await userEvent.click(button("기록 250개 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(3));
  await act(async () => wire.reply("agents.history_delete", { deleted: ids(200, 400), kept: [] }));
  await waitFor(() => expect(sent()).toHaveLength(4));
  await act(async () => wire.reply("agents.history_delete", { deleted: ids(400, 450), kept: [] }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(sent().map(({ params }) => (params as { ids: string[] }).ids)).toEqual([
    ids(0, 200),
    ids(200, 400),
    ids(200, 400),
    ids(400, 450),
  ]);
  expect(bar.getByText("250개의 기록을 지웠습니다.")).toBeInTheDocument();
});

test("what may be gone after a lost answer is not said to be there", async () => {
  const { wire, sent, onClose } = await ask([entry("1"), entry("2"), entry("3")]);
  fireEvent.click(button("기록 3개 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  await act(async () => wire.close());
  const said = within(dialog());
  expect(await said.findByText("3개는 지워졌는지 확인하지 못했습니다.")).toBeInTheDocument();
  expect(said.getByRole("alert")).toHaveTextContent("연결이 끊겨 실행 결과를 확인하지 못했습니다.");
  await act(async () => wire.connect());
  fireEvent.click(button("다시 시도"));
  await waitFor(() => expect(sent()).toHaveLength(2));
  expect(sent()[1]).toMatchObject({ params: { ids: ["1", "2", "3"] }, clientRequestId: sent()[0]!.clientRequestId });
  await act(async () => wire.reply("agents.history_delete", { deleted: ["1", "2", "3"], kept: [] }));
  await waitFor(() => expect(onClose).toHaveBeenCalledOnce());
});

test("rows are chosen beside what opens them, and what goes from the list is not chosen any more", async () => {
  const { wire, sent, say, asked, reply } = await openHistory([
    entry("a"),
    entry("b", { closedHow: "imported" as never }),
    entry("c"),
  ]);
  const bar = within(region());
  await userEvent.click(bar.getByRole("button", { name: "기록 지우기" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(bar.getByRole("button", { name: "기록 지우기" })).toHaveAccessibleDescription("지울 기록을 선택하세요.");
  await userEvent.click(check("지난 작업 a"));
  await userEvent.click(check("지난 작업 c"));
  expect(bar.getByText("2개 선택")).toBeInTheDocument();
  // Choosing opens nothing.
  expect(screen.queryByRole("article")).toBeNull();
  await say("agents.history_deleted");
  await asked(2);
  // While they are read again the rows and the choice stay.
  expect(check("지난 작업 a").checked).toBe(true);
  await reply(page([entry("b", { closedHow: "imported" as never }), entry("c")]));
  expect(bar.getByText("1개 선택")).toBeInTheDocument();
  await userEvent.click(bar.getByRole("button", { name: "기록 지우기" }));
  // One is asked about as in its tab.
  expect(dialog()).toHaveAccessibleName("이 기록을 지울까요? — 지난 작업 c");
  await act(async () => wire.reply("agents.past", linked()));
  await userEvent.click(button("기록 지우기"));
  await waitFor(() => expect(sent()).toHaveLength(1));
  expect(sent()[0]!.params).toEqual({ ids: ["c"] });
});

test("a deletion does not disturb a word that is being composed", async () => {
  const { say, asked, reply } = await openHistory([entry("a"), entry("b")]);
  const words = within(region()).getByRole<HTMLInputElement>("searchbox", { name: "찾는 말" });
  words.focus();
  fireEvent.compositionStart(words);
  fireEvent.change(words, { target: { value: "하" } });
  await say("agents.history_deleted");
  await asked(2);
  await reply(page([entry("b")]));
  expect(within(region()).getByRole("searchbox", { name: "찾는 말" })).toBe(words);
  expect(words).toHaveFocus();
  expect(words.value).toBe("하");
  expect(screen.queryByRole("dialog")).toBeNull();
});

const openTask = async (each: AgentTask) => {
  const { wire } = await renderAgents([], { gets: [each] });
  await act(async () => void openTarget({ kind: "agent", id: each.id }));
  if (each.closedHow === "archived") await screen.findByText("목록에서 정리한 작업입니다");
  else await screen.findByRole("article", { name: "에이전트 작업 상세" });
  await settle();
  if (each.mode === "chat") await screen.findByRole("log", { name: "대화" });
  return wire;
};
async function menuItems() {
  const items: (string | null)[] = [];
  for (const trigger of screen.getAllByRole("button", { name: "더 보기" })) {
    await userEvent.click(trigger);
    items.push(...(await screen.findAllByRole("menuitem")).map((item) => item.textContent));
    await userEvent.keyboard("{Escape}");
  }
  return items;
}

test.each([
  ["a conversation", chatTask("c", "idle")],
  ["a terminal", task("c", "running")],
])("an_open_task_has_no_delete: %s", async (_, each) => {
  await openTask(each);
  expect(await menuItems()).not.toEqual(expect.arrayContaining([expect.stringMatching(/기록 지우기|연결 해제/)]));
  expect(screen.queryByRole("button", { name: /기록 지우기|연결 해제/ })).toBeNull();
});

test.each([
  ["a conversation", { ...chatTask("c", "closed"), closedHow: "ended" as const }, "기록 지우기"],
  ["a terminal", { ...task("c", "closed"), closedHow: "ended" as const }, "기록 지우기"],
  ["an archived terminal", { ...task("c", "closed"), closedHow: "archived" as const }, "기록 지우기"],
  ["one that went on in a terminal", { ...task("c", "closed"), wasChat: true }, "기록 지우기"],
  ["an imported one", { ...chatTask("c", "closed"), closedHow: "imported" as never }, "연결 해제"],
])("a closed task can be deleted in its tab: %s", async (_, each, label) => {
  const wire = await openTask(each);
  expect(await menuItems()).toEqual([label]);
  await userEvent.click(screen.getByRole("button", { name: "더 보기" }));
  await userEvent.click(await screen.findByRole("menuitem", { name: label }));
  await waitFor(() => expect(screen.getByRole("dialog")).toHaveAccessibleName(/ — 작업 c$/));
  expect(button("취소")).toHaveFocus();
  expect(wire.requests("agents.history_delete")).toHaveLength(0);
});
