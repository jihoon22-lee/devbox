import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatConversation, ChatFailure, ChatTimeline } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useNotifications } from "../../notifications/store";
import { ProjectDataProvider } from "../../projects/ProjectData";
import { ProjectWire } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { AgentDetail } from "../detail/AgentDetail";
import { useDrafts } from "../detail/drafts";
import { useAgentsData } from "../hooks";
import type { AgentTask } from "../model";
import { chatTask, conversation, profiles } from "../test-fixtures";
import { renderAgents, settle } from "../test-panes";
import { useAgentsUi } from "../ui";
import { ChatTab } from "./ChatTab";
import { openedOf } from "./opened";
import { askForRequest } from "./requested";
import { boxText, requestRow, sizedList, typeText } from "./testing";

// A conversation shows no terminal; xterm would only complain about jsdom.
vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => null }));

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  useAgentsUi.setState({ detailTabs: {} });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const history: ChatTimeline = {
  items: [
    { position: 1, atMs: 1, turn: null, open: false, body: { kind: "user", text: "처음" }, part: 0, shown: null },
  ],
  change: 1,
  more: false,
};

async function mount(state: Partial<ChatConversation> = {}, task: AgentTask = chatTask("c"), rows = history) {
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <ChatTab task={task} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => wire.reply("agents.timeline", rows));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(1));
  await act(async () => wire.reply("agents.profiles", { items: profiles }));
  await act(async () => wire.reply("agents.conversation", conversation("c", state)));
  await screen.findByText("처음");
  return wire;
}
/** What is announced. Some of its boxes are there before they say anything. */
const said = () => screen.queryAllByRole("status").filter((each) => each.textContent);
const line = () => said()[0]?.textContent ?? "";
const long = () => Date.now() - 31_000;

test.each<[string, Partial<ChatConversation>, string]>([
  ["starting", { process: "starting" }, "대화를 여는 중…"],
  ["a turn", { turn: { id: "t", by: "user", startedMs: Date.now() - 65_000 } }, "답변 중"],
  ["sending", { sending: Date.now() }, "지시를 보내는 중…"],
  ["sending with no sign", { sending: long() }, "도구가 지시를 받았다는 표시가 없습니다."],
  ["compacting", { compacting: Date.now() }, "문맥을 압축하는 중…"],
  ["compacting with no sign", { compacting: long() }, "도구가 압축을 시작했다는 표시가 없습니다."],
  [
    "compacting in a turn",
    { compacting: long(), turn: { id: "t", by: "user", startedMs: long() } },
    "문맥을 압축하는 중…",
  ],
  [
    "a setting not answered",
    { pending: [{ key: "model", value: "m", state: "asked", message: null, atMs: long() }] },
    "도구가 바꾼 설정에 답하지 않습니다.",
  ],
  ["stopping", { stopping: Date.now(), turn: { id: "t", by: "user", startedMs: long() } }, "중단하는 중…"],
  ["off", { process: "off" }, "도구를 꺼 두었습니다. 지시를 보내면 이 대화를 이어서 엽니다."],
  [
    "unknown",
    { process: "unknown" },
    "Devbox가 이 대화의 도구와 통신하지 못합니다. 내용은 볼 수 있습니다. [재연결]하면 그 도구를 끝내고 이 대화를 이어서 엽니다.",
  ],
])("the process line: %s", async (_name, state, text) => {
  await mount(state);
  expect(line()).toBe(text);
});

test("a preparation that runs is named while starting", async () => {
  await mount({ process: "starting" }, chatTask("c", "preparing"), {
    ...history,
    items: [
      ...history.items,
      {
        position: 2,
        atMs: 2,
        turn: null,
        open: true,
        body: { kind: "preparation", output: { text: "", leftOut: 0 }, status: "running" },
        part: 0,
        shown: null,
      },
    ],
  });
  expect(line()).toBe("준비 명령을 실행하는 중…");
});

test("at rest there is no line", async () => {
  await mount({ pending: [{ key: "model", value: "m", state: "asked", message: null, atMs: Date.now() }] });
  expect(said()).toEqual([]);
});

test.each<[ChatFailure, string, string, string?]>([
  [{ type: "start", text: "spawn failed" }, "대화를 시작하지 못했습니다", "[재연결]을 누르세요.", "spawn failed"],
  [
    { type: "prepare", code: 2 },
    "준비 명령이 실패했습니다(종료 코드 2)",
    "대화의 출력을 보고 고친 뒤 [재연결]을 누르세요.",
  ],
  [
    { type: "lost" },
    "답변 중에 도구가 종료되었습니다",
    "[재연결]하면 이 대화를 이어서 엽니다. 지시는 저절로 보내지 않습니다.",
  ],
  [
    { type: "open", why: { type: "signIn" } },
    "Claude Code에 로그인하지 않았습니다",
    "새 터미널에서 로그인한 뒤 [재연결]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "gone" } },
    "도구에 이 대화의 기록이 없습니다",
    "[터미널에서 새로 시작]을 누르거나 [같은 지시로 새 작업]으로 다시 시작하세요.",
  ],
  [
    { type: "open", why: { type: "inUse" } },
    "다른 프로그램이 이 대화를 쓰고 있습니다",
    "그 프로그램을 끝낸 뒤 [재연결]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "otherConversation" } },
    "도구가 다른 대화를 열어 아무것도 보내지 않았습니다",
    "[재연결]을 누르세요. 다시 같으면 [터미널에서 새로 시작]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "otherSettings" } },
    "도구가 고른 모델이나 권한을 쓰지 않아 멈췄습니다",
    "[터미널에서 새로 시작]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "folderFiles", files: [".codex/config.toml"] } },
    "작업 폴더에 확인하지 않은 도구 설정이 있습니다",
    "[재연결]을 누르면 설정을 쓸지 묻습니다.",
  ],
  [
    { type: "open", why: { type: "tooOld", version: "0.1" } },
    "도구 버전(0.1)이 낮아 대화를 열 수 없습니다",
    "도구를 업데이트한 뒤 [재연결]을 누르거나 [터미널에서 새로 시작]을 누르세요.",
  ],
  [
    { type: "open", why: { type: "tool", message: "<b>bad</b>" } },
    "도구가 대화를 열지 못했습니다",
    "내용을 확인하고 [재연결]을 누르세요.",
    "<b>bad</b>",
  ],
])("a failure %o says what to do", async (failure, title, next, words) => {
  await mount({ process: "off", failure }, chatTask("c", "failed"));
  await screen.findByText(title);
  const status = said()[0]!;
  expect(within(status).getByText(next)).toBeInTheDocument();
  if (words) expect(within(status).getByText(words)).toBeInTheDocument();
  expect(status.textContent).toBe(title + next + (words ?? ""));
});

test("a failure before the first tool is the task's own", async () => {
  await mount({ process: "off", generation: 0 }, { ...chatTask("c", "failed"), reason: "branch_exists" });
  const status = said()[0]!;
  expect(within(status).getByText("에이전트 작업이 실패했습니다")).toBeInTheDocument();
  expect(within(status).getByText("[같은 지시로 새 작업]으로 다시 시작하세요.")).toBeInTheDocument();
});

test("a closed conversation has its items and no line", async () => {
  await mount({ process: "off" }, chatTask("c", "closed"));
  expect(said()).toEqual([]);
  expect(screen.getByText("처음")).toBeInTheDocument();
});

const permissions = [{ value: "wide", label: "모두 허용", note: "" }];
test.each<[ChatConversation["reported"], string | null]>([
  [{ permission: { value: "wide", detail: "never" } }, "권한: 모두 허용 · never"],
  [{ permission: { detail: "자동 검토" } }, "권한: 자동 검토"],
  [{}, null],
])("the permission the tool reports: %o", async (reported, text) => {
  await mount({ reported, permissions });
  if (text) expect(screen.getByText(text)).toBeInTheDocument();
  else expect(screen.queryByText(/^권한:/)).not.toBeInTheDocument();
});

function Detail() {
  const data = useAgentsData();
  return <AgentDetail id="c" data={data} />;
}
async function detail(task: AgentTask) {
  const wire = new ProjectWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <Detail />
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
  await act(async () => wire.reply("agents.get", task));
  await screen.findByRole("tab", { name: "대화" });
  return wire;
}
const tabs = () => screen.getAllByRole("tab").map((tab) => tab.textContent);

test("a conversation task without a base branch has three tabs and reads no terminals", async () => {
  useAgentsUi.setState({ detailTabs: { c: "terminal" } });
  const wire = await detail({ ...chatTask("c"), location: "managed", baseBranch: null, worktreePath: null });
  expect(tabs()).toEqual(["대화", "파일", "변경"]);
  expect(screen.getByRole("tab", { name: "대화" })).toHaveAttribute("aria-selected", "true");
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  expect(wire.requests("terminal.list")).toHaveLength(0);
  // The conversation's own box, not also the terminal task's.
  expect(screen.getAllByLabelText("에이전트에게 보낼 지시")).toHaveLength(1);
});

test("with a base branch there are commits and runs, and a closed one is still read", async () => {
  const wire = await detail(chatTask("c", "closed"));
  expect(tabs()).toEqual(["대화", "파일", "변경", "커밋", "실행"]);
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
});

test("a_request_for_the_focus_is_used_once", async () => {
  const wire = await detail(chatTask("c"));
  const box = () => screen.getByLabelText("에이전트에게 보낼 지시");
  expect(box()).not.toHaveFocus();
  fireEvent.click(screen.getByRole("tab", { name: "변경" }));
  await waitFor(() => expect(wire.requests("agents.changes")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.changes", {
      base: "main",
      ahead: 1,
      behind: 0,
      headOid: "h",
      baseOid: "b",
      prefix: "",
      files: [{ path: "a.txt", oldPath: null, status: "modified", added: 1, removed: 1 }],
    }),
  );
  await waitFor(() => expect(wire.requests("agents.patch")).toHaveLength(1));
  await act(async () =>
    wire.reply("agents.patch", {
      patch: "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-old text\n+new text\n",
      truncated: false,
    }),
  );
  fireEvent.click(await screen.findByRole("button", { name: "변경 전 1줄" }));
  fireEvent.click(await screen.findByRole("button", { name: "지시에 인용" }));
  expect(screen.getByRole("tab", { name: "대화" })).toHaveAttribute("aria-selected", "true");
  await waitFor(() => expect(box()).toHaveFocus());

  fireEvent.click(screen.getByRole("tab", { name: "파일" }));
  const tab = screen.getByRole("tab", { name: "대화" });
  tab.focus();
  fireEvent.click(tab);
  expect(box()).not.toHaveFocus();
  expect(tab).toHaveFocus();
});

describe("an_opened_conversation_can_be_written_in_at_once", () => {
  const box = () => screen.findByRole("textbox", { name: "에이전트에게 보낼 지시" });
  const pane = () => document.querySelector("[data-pane-target='agent:c']");
  async function open(task: AgentTask) {
    resetWorkbench();
    localStorage.clear();
    useDrafts.setState({ text: {}, marks: {}, revisions: {} });
    const { wire } = await renderAgents([task]);
    wire.handlers["agents.timeline"] = () => history;
    wire.handlers["agents.conversation"] = () => conversation("c");
    const opens = () => act(async () => void openTarget({ kind: "agent", id: "c" }));
    await opens();
    await screen.findByRole("tab", { name: "대화" });
    await settle();
    return { wire, opens };
  }

  test("the pane's request goes to the box, where a held Enter does nothing", async () => {
    const { wire, opens } = await open(chatTask("c"));
    expect(await box()).toHaveFocus();
    fireEvent.keyDown(await box(), { key: "Enter", repeat: true });
    fireEvent.keyDown(await box(), { key: "Enter", repeat: true });
    fireEvent.keyUp(await box(), { key: "Enter" });
    expect(boxText()).toBe("");
    act(() => typeText("글"));
    expect(boxText()).toBe("글");
    // Opened again from the list, or gone to with F6.
    screen.getByRole("tab", { name: "대화" }).focus();
    await opens();
    expect(await box()).toHaveFocus();
    expect(wire.requests("agents.submit")).toHaveLength(0);
  });

  test("on another tab the pane itself keeps it", async () => {
    useAgentsUi.setState({ detailTabs: { c: "files" } });
    await open(chatTask("c"));
    expect(pane()).toHaveFocus();
    // Going to the conversation by hand asks for nothing.
    const tab = screen.getByRole("tab", { name: "대화" });
    tab.focus();
    fireEvent.click(tab);
    expect(await box()).toBeInTheDocument();
    expect(tab).toHaveFocus();
  });

  test("a requested card keeps the focus", async () => {
    resetWorkbench();
    localStorage.clear();
    const { wire } = await renderAgents([chatTask("c")]);
    wire.handlers["agents.timeline"] = () => ({ ...history, items: [requestRow(1)] });
    useNotifications
      .getState()
      .push({ key: "agent:c", id: "c", kind: "agent", title: "작업 c", body: "승인", request: 1 });
    await act(async () => {
      openTarget({ kind: "agent", id: "c" });
      askForRequest("c");
    });
    await waitFor(() => expect(wire.requests("agents.conversation").length).toBeGreaterThan(0));
    // The composer is there first, and nothing is known yet.
    expect(await box()).not.toHaveFocus();
    expect(pane()).toHaveFocus();
    await act(async () => wire.reply("agents.conversation", conversation("c", { requests: [1] })));
    await waitFor(() => expect(document.querySelector("[data-row='1']")).toHaveFocus());
    useNotifications.getState().clear();
  });

  test("in a closed task there is no box to go to", async () => {
    await open(chatTask("c", "closed"));
    expect(pane()).toHaveFocus();
  });
});

test("a_closed_conversation_only_reads", async () => {
  await mount({ queue: { paused: "ended", direct: null, items: [] } }, chatTask("c", "closed"));
  expect(screen.getByText("처음")).toBeInTheDocument();
  expect(screen.queryByLabelText("에이전트에게 보낼 지시")).not.toBeInTheDocument();
  expect(screen.queryByRole("region", { name: "예약 목록" })).not.toBeInTheDocument();
  expect(said()).toEqual([]);
});

test("the running time is shown outside what is announced", async () => {
  await mount({ turn: { id: "t", by: "user", startedMs: Date.now() - 65_000 } });
  expect(line()).toBe("답변 중");
  expect(said()[0]!.parentElement).toHaveTextContent("답변 중 · 1분");
});

test("a failure is told for a failed task only", async () => {
  await mount({ process: "starting", failure: { type: "lost" } }, chatTask("c", "preparing"));
  expect(line()).toBe("대화를 여는 중…");
});

test("the first waiting request is announced, and once", async () => {
  const turn = { id: "t", by: "user" as const, startedMs: Date.now() };
  const wire = await mount({ turn });
  // A region that comes together with its text is not read out.
  const count = screen.getAllByRole("status").find((status) => status !== processStatus())!;
  expect(count).toBeEmptyDOMElement();
  const sub = wire.sent.filter((m) => m.topic === "agents.changed").at(-1)!;
  for (const requests of [[1], [1, 2], []]) {
    const reads = wire.requests("agents.conversation").length;
    await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: {} }));
    await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(reads + 1));
    await act(async () => wire.reply("agents.conversation", conversation("c", { turn, requests })));
    const text = requests.length ? `답을 기다리는 요청 ${requests.length}개` : "";
    await waitFor(() => expect(count.textContent).toBe(text));
    expect(screen.getAllByRole("status").map((status) => status.textContent)).toEqual(["답변 중", text]);
  }
  expect(count).toBeInTheDocument();
});

test("a_request_far_above_is_shown", async () => {
  const rows: ChatTimeline = {
    items: [{ ...history.items[0]!, position: 200 }],
    change: 1,
    more: true,
  };
  const wire = await mount({ requests: [3] }, chatTask("c"), rows);
  expect(screen.getByText("답을 기다리는 요청 1개")).toBeInTheDocument();
  await act(async () => fireEvent.click(screen.getByRole("button", { name: "요청 보기" })));
  await waitFor(() => expect(wire.requests("agents.timeline").at(-1)).toMatchObject({ params: { before: 200 } }));
  await act(async () =>
    wire.reply("agents.timeline", {
      items: [
        {
          position: 3,
          atMs: 3,
          turn: null,
          open: true,
          body: {
            kind: "request",
            id: "q",
            ask: { type: "permission", action: "command", subject: "make far", files: [] },
            answers: ["refuse"],
            complete: true,
            state: { type: "open" },
          },
          part: 0,
          shown: "s",
        },
      ],
      change: 1,
      more: false,
    }),
  );
  expect(await screen.findByText("make far")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "거절" })).toBeInTheDocument();
});

test("what was opened in an answer is kept for its task", async () => {
  const code = `\`\`\`\n${"줄\n".repeat(41)}\`\`\``;
  const rows: ChatTimeline = {
    ...history,
    items: [
      ...history.items,
      { ...history.items[0]!, position: 2, body: { kind: "answer", text: code, questions: [] } },
    ],
  };
  await mount({}, chatTask("kept"), rows);
  fireEvent.click(screen.getByRole("button", { name: "모두 보기 (41줄)" }));
  expect(openedOf("kept").get("2:answer:0")).toBe(true);
  expect(openedOf("c").has("2:answer:0")).toBe(false);
  cleanup();
  await mount({}, chatTask("kept"), rows);
  expect(screen.queryByRole("button", { name: /모두 보기/ })).not.toBeInTheDocument();
});
