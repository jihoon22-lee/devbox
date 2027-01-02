import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ChatConversation, ChatTimeline, TimelineItem } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { TooltipProvider } from "../../../ui";
import { openTarget } from "../../../workbench/open";
import { resetWorkbench } from "../../../workbench/store";
import { useNotifications } from "../../notifications/store";
import { ProjectDataProvider } from "../../projects/ProjectData";
import { ProjectWire } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { call, child, group } from "../delegation/test-children";
import { AgentDetail } from "../detail/AgentDetail";
import detailStyles from "../detail/Detail.module.css";
import { useDrafts, useSending } from "../detail/drafts";
import { useAgentsData } from "../hooks";
import type { AgentTask } from "../model";
import { chatTask, task as cliTask, conversation } from "../test-fixtures";
import { renderAgents, settle } from "../test-panes";
import { useAgentsUi } from "../ui";
import { openedOf } from "./opened";
import { useParts } from "./parts/parts";
import { askForRequest } from "./requested";
import { forgetWindow } from "./submission";
import { row as instruction } from "./test-composer";
import { fakeLayout } from "./test-layout";
import { answerChange, history, line, mountTab as mount, said, silence } from "./test-tab";
import { boxText, requestRow, sizedList, typeText } from "./testing";

// A conversation shows no terminal; xterm would only complain about jsdom.
vi.mock("../../terminal/TerminalView", () => ({ TerminalView: () => null }));

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  useAgentsUi.setState({ detailTabs: {} });
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  useSending.setState({ keys: {} });
  useParts.setState({ parts: {} });
  forgetWindow();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

const answers = { id: "t", by: "user" as const, startedMs: 1 };
/** `true`: and the tool gives no sign for a while. */
test.each<[string, Partial<ChatConversation>, string, boolean?]>([
  ["starting", { process: "starting" }, "대화를 여는 중…"],
  ["a turn", { turn: answers }, "답변 중"],
  ["sending", { sending: 1 }, "지시를 보내는 중…"],
  ["sending with no sign", { sending: 1 }, "도구가 지시를 받았다는 표시가 없습니다.", true],
  ["compacting", { compacting: 1 }, "문맥을 압축하는 중…"],
  ["compacting with no sign", { compacting: 1 }, "도구가 압축을 시작했다는 표시가 없습니다.", true],
  ["compacting in a turn", { compacting: 1, turn: answers }, "문맥을 압축하는 중…", true],
  [
    "a setting not answered",
    { pending: [{ key: "model", value: "m", state: "asked", message: null, atMs: 1 }] },
    "도구가 바꾼 설정에 답하지 않습니다.",
    true,
  ],
  [
    "a setting on its way",
    { pending: [{ key: "model", value: "m", state: "asked", message: null, atMs: 1 }] },
    "바꾼 설정을 확인하는 중…",
  ],
  ["stopping", { stopping: 1, turn: answers }, "중단하는 중…"],
  ["off", { process: "off" }, "도구를 꺼 두었습니다. 지시를 보내면 이 대화를 이어서 엽니다."],
  [
    "unknown",
    { process: "unknown" },
    "Devbox가 이 대화의 도구와 통신하지 못합니다. 내용은 볼 수 있습니다. [재연결]하면 그 도구를 끝내고 이 대화를 이어서 엽니다.",
  ],
])("the process line: %s", async (_name, state, text, silent) => {
  await mount(state);
  if (silent) silence();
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
  await mount();
  expect(said()).toEqual([]);
});

test("a closed conversation has its items and no line", async () => {
  await mount({ process: "off" }, chatTask("c", "closed"));
  expect(said()).toEqual([]);
  expect(screen.getByText("처음")).toBeInTheDocument();
});

const permissions = [
  { value: "narrow", label: "읽기만", note: "" },
  { value: "wide", label: "모두 허용", note: "" },
];
test.each<[ChatConversation["reported"], string, string?]>([
  [{ permission: { value: "wide", detail: "never" } }, "권한: 모두 허용", "도구가 말한 권한: never"],
  [{ permission: { detail: "자동 검토" } }, "권한: 도구 설정대로", "도구가 말한 권한: 자동 검토"],
  [{}, "권한: 도구 설정대로"],
])("the permission the tool reports: %o", async (reported, name, told) => {
  await mount({ reported, permissions });
  const head = screen.getByRole("group", { name: "대화 설정" });
  fireEvent.keyDown(within(head).getByRole("button", { name }), { key: "Enter" });
  const list = screen.getByRole("menu", { name: "권한" });
  if (told) expect(list).toHaveAccessibleDescription(told);
  else expect(list).not.toHaveAttribute("aria-describedby");
});

function Detail() {
  const data = useAgentsData();
  return <AgentDetail id="c" data={data} />;
}
async function detail(task: AgentTask, first = "대화") {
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
  await screen.findByRole("tab", { name: first });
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
  await answerChange(wire);
  fireEvent.click(await screen.findByRole("button", { name: "변경 전 1줄" }));
  fireEvent.click(await screen.findByRole("button", { name: "지시에 인용" }));
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  await act(async () => wire.reply("secrets.mask", { ...(wire.request("secrets.mask").params as object), count: 0 }));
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
    // jsdom has no hit testing. Exercise the real permission card, not the row's error state.
    fakeLayout();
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
    expect(document.querySelector("[data-row='1'] [data-allow]")).toBeInTheDocument();
    expect(screen.queryByText("이 항목을 그리지 못했습니다")).toBeNull();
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

test.each([false, true])("while a command is written the way to a terminal is there, popout: %s", async (popout) => {
  await mount({ commands: [{ name: "review", description: "" }] }, undefined, undefined, popout);
  typeText("/");
  expect(await screen.findByRole("option", { name: "/review" })).toBeInTheDocument();
  expect(await screen.findByText(/^로그인처럼 터미널 화면이 필요한 명령은/)).toBeInTheDocument();
  expect(screen.queryAllByRole("button", { name: "터미널에서 열기" })).toHaveLength(popout ? 0 : 1);
});

test("the running time is shown outside what is announced", async () => {
  await mount({ turn: { id: "t", by: "user", startedMs: Date.now() - 65_000 } });
  expect(line()).toBe("답변 중");
  expect(said()[0]!.parentElement).toHaveTextContent("답변 중 · 1분");
});

test("a failure is told at once, also before the list of tasks says so", async () => {
  await mount({ process: "off", failure: { type: "lost" } }, chatTask("c", "running"));
  expect(line()).toContain("답변 중에 도구가 종료되었습니다");
});

test("the first waiting request is announced, and once", async () => {
  const turn = { id: "t", by: "user" as const, startedMs: Date.now() };
  const wire = await mount({ turn });
  // A region that comes together with its text is not read out.
  const count = screen.getAllByRole("status").find((status) => status.tagName === "SPAN")!;
  expect(count).toBeEmptyDOMElement();
  for (const requests of [[1], [1, 2], []]) {
    await wire.become({ turn, requests });
    const text = requests.length ? `답을 기다리는 요청 ${requests.length}개` : "";
    await waitFor(() => expect(count.textContent).toBe(text));
    const told = said().filter((status) => status.textContent?.includes("기다리는 요청"));
    expect(told).toHaveLength(requests.length ? 1 : 0);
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

/** A conversation in the detail of its task, once it was read. */
async function talk(state: Partial<ChatConversation>, items = history.items) {
  const wire = await detail(chatTask("c"));
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(1));
  await act(async () => {
    wire.reply("agents.timeline", { ...history, items });
    wire.reply("agents.conversation", conversation("c", state));
  });
  return wire;
}
const running = { id: "t", by: "user" as const, startedMs: Date.now() };

test("every_part_has_its_name", async () => {
  fakeLayout();
  const wire = await talk(
    {
      turn: running,
      requests: [2],
      queue: { paused: null, direct: null, items: ["i1", "i2"].map((id) => instruction(id, { state: "queued" })) },
      work: [{ id: "w", command: "sleep 60", process: true }],
      context: { used: 10, size: 100 },
      commands: [{ name: "review", description: "" }],
      permissions,
    },
    [...history.items, requestRow(2)],
  );
  const part = within(await screen.findByRole("tabpanel", { name: "대화" }));
  const head = within(part.getByRole("group", { name: "대화 설정" }));
  expect(part.getByRole("meter", { name: "문맥" })).toBeInTheDocument();
  const list = part.getByRole("log", { name: "대화" });
  expect(list).toHaveAttribute("aria-live", "off");
  const rows = within(list).getAllByRole("article");
  expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual(["나", "승인 요청"]);
  expect(part.getByRole("button", { name: "도구가 띄운 작업 1개" })).toHaveAttribute("aria-expanded");
  expect(said().map((status) => status.textContent)).toEqual(
    expect.arrayContaining(["답을 기다리는 중", "답을 기다리는 요청 1개"]),
  );
  expect(within(part.getByRole("list", { name: "전송 예약" })).getAllByRole("listitem")).toHaveLength(2);
  expect(part.getByRole("textbox", { name: "에이전트에게 보낼 지시" })).toBeInTheDocument();

  typeText("/");
  const candidates = await screen.findByRole("listbox", { name: "후보" });
  expect(within(candidates).getByRole("option", { name: "/review" })).toBeInTheDocument();
  for (const name of ["모델", "추론", "권한"]) {
    fireEvent.keyDown(head.getByRole("button", { name: new RegExp(`^${name}: `) }), { key: "Enter" });
    const menu = screen.getByRole("menu", { name });
    if (name === "권한") expect(within(menu).getAllByRole("menuitemradio").length).toBeGreaterThan(1);
    fireEvent.keyDown(menu, { key: "Escape" });
  }
  fireEvent.click(part.getByRole("button", { name: "예약 멈추기" }));
  await waitFor(() => expect(wire.requests("agents.queue")).toHaveLength(1));
  await act(async () => wire.fail("agents.queue"));
  expect(part.getByRole("alert")).not.toBeEmptyDOMElement();
});

test("the_boxes_that_speak_are_there_first", async () => {
  const wire = await mount();
  const boxes = screen.getAllByRole("status").filter((box) => !box.closest("[role='group'], header"));
  const told = document.querySelector("[data-chat]")!.lastElementChild;
  expect(told).toHaveAttribute("aria-live", "polite");
  expect(told).toBeEmptyDOMElement();
  for (const box of boxes) expect(box).toBeEmptyDOMElement();
  await wire.become({ turn: running, requests: [1] });
  await waitFor(() => expect(said()).toHaveLength(2));
  // Not new ones, which some screen readers do not read.
  for (const box of said()) expect(boxes).toContain(box);
});

test.each(["send", "allow"])("a press of %s during reconnection never leaves after welcome", async (action) => {
  fakeLayout();
  const approving = action === "allow";
  const state = approving ? { turn: running, requests: [2] } : {};
  const rows = approving ? { ...history, items: [...history.items, requestRow(2)] } : history;
  const wire = await mount(state, undefined, rows);
  typeText("다음 지시");
  const button = () => screen.getByRole("button", { name: approving ? "이번만 허용" : /^보내기/ });
  const ready = () =>
    waitFor(() => {
      expect(button()).toBeEnabled();
      expect(button()).not.toHaveAttribute("aria-disabled", "true");
    });
  await ready();
  await act(async () => wire.close());
  let welcome: unknown;
  vi.spyOn(wire, "deliver").mockImplementationOnce((msg) => {
    welcome = msg;
  });
  await act(async () => wire.connect());
  expect(welcome).toMatchObject({ type: "welcome" });
  expect(wire.client.state).toBe("reconnecting");
  if (approving) expect(button()).toHaveAttribute("aria-disabled", "true");
  else expect(button()).toBeDisabled();
  fireEvent.click(button());
  await act(async () => wire.deliver(welcome));
  await waitFor(() => expect(wire.requests("agents.timeline")).toHaveLength(2));
  await act(async () => wire.reply("agents.timeline", rows));
  await waitFor(() => expect(wire.requests("agents.conversation")).toHaveLength(2));
  await act(async () => wire.reply("agents.conversation", conversation("c", state)));
  await ready();
  expect(boxText()).toBe("다음 지시");
  for (const method of ["agents.submit", "agents.respond"]) expect(wire.requests(method)).toHaveLength(0);
  fireEvent.click(button());
  await waitFor(() => expect(wire.requests(approving ? "agents.respond" : "agents.submit")).toHaveLength(1));
});

test("a_card_tells_what_it_asks", async () => {
  fakeLayout();
  const files = {
    ...requestRow(3),
    body: {
      ...requestRow(3).body,
      ask: {
        type: "permission",
        action: "files",
        subject: "",
        files: ["a.ts", "b.ts"].map((path) => ({ path, change: { type: "delete" }, diff: "", leftOut: 0 })),
      },
    },
  } as unknown as TimelineItem;
  const question = {
    ...requestRow(4),
    body: {
      ...requestRow(4).body,
      ask: { type: "question", text: "어느 쪽으로 할까요?", fields: [] },
      answers: ["accept"],
    },
  } as unknown as TimelineItem;
  await mount({ turn: running, requests: [2, 3, 4] }, undefined, {
    ...history,
    items: [...history.items, requestRow(2), files, question],
  });
  const [command, change, asked] = [2, 3, 4].map((at) => document.querySelector<HTMLElement>(`[data-row='${at}']`)!);
  const buttons = (row: HTMLElement) => within(row).getAllByRole("button", { name: /^(이번만 허용|거절|확인)$/ });
  for (const each of [command!, ...buttons(command!)]) {
    expect(each).toHaveAccessibleDescription("명령을 실행하려고 합니다 rm -rf build");
  }
  for (const each of [change!, ...buttons(change!)])
    expect(each).toHaveAccessibleDescription("파일을 바꾸려고 합니다 삭제 a.ts, 삭제 b.ts");
  for (const each of [asked!, ...buttons(asked!)])
    expect(each).toHaveAccessibleDescription("질문에 답해 주세요 어느 쪽으로 할까요?");
  expect(document.querySelector("[data-row='1']")).not.toHaveAttribute("aria-describedby");
});

test("a_conflict_is_seen_in_a_low_pane", async () => {
  const wire = await detail(chatTask("c"));
  await waitFor(() => expect(wire.requests("agents.rebase_status")).toHaveLength(1));
  await act(async () => wire.reply("agents.rebase_status", { owned: true, files: ["a.txt"], uncommitted: 0 }));
  const shut = [detailStyles.header, detailStyles.actions].map((name) => document.querySelector(`.${name}`)!);
  const box = document.getElementById(
    screen.getByRole("button", { name: "작업 정보" }).getAttribute("aria-controls")!,
  )!;
  // What a low pane does not draw is these two, side by side with what has to be seen.
  for (const each of shut) expect(each.parentElement).toBe(box);
  const conflict = await screen.findByText(/a\.txt/);
  fireEvent.keyDown(screen.getByRole("button", { name: /더 보기/ }), { key: "Enter" });
  fireEvent.click(screen.getByRole("menuitem", { name: "검토 시작" }));
  await waitFor(() => expect(wire.requests("agents.review")).toHaveLength(1));
  await act(async () => wire.fail("agents.review"));
  const failure = await within(box).findByRole("alert");
  for (const each of shut) for (const seen of [conflict, failure]) expect(each).not.toContainElement(seen);
});

test("what could not be cleaned up is all of the folded header that a low pane draws", async () => {
  await detail({ ...chatTask("c"), state: "closed", cleanupError: "x" });
  const notice = (await screen.findByText(/^정리하지 못한 항목이/)).parentElement!;
  // `Detail.module.css` goes by these places.
  expect(notice).toHaveClass(detailStyles.cleanup!);
  expect(notice.parentElement).toHaveClass(detailStyles.header!);
  expect(notice.parentElement!.parentElement).toHaveClass(detailStyles.about!);
});

test("what a low pane folds away is unfolded for this pane, also after a look at another tab", async () => {
  await talk({});
  const fold = () => screen.getByRole("button", { name: "작업 정보" });
  const box = document.getElementById(fold().getAttribute("aria-controls")!)!;
  expect(fold()).toHaveAttribute("aria-expanded", "false");
  expect(box).not.toHaveAttribute("data-open");
  fold().focus();
  fireEvent.click(fold());
  expect(fold()).toHaveAttribute("aria-expanded", "true");
  expect(fold()).toHaveFocus();
  expect(box).toHaveAttribute("data-open");
  fireEvent.click(screen.getByRole("tab", { name: "파일" }));
  fireEvent.click(screen.getByRole("tab", { name: "대화" }));
  expect(fold()).toHaveAttribute("aria-expanded", "true");
  fireEvent.click(fold());
  expect(fold()).toHaveAttribute("aria-expanded", "false");
});

test("a terminal task has nothing to fold", async () => {
  await detail(cliTask("c"), "터미널");
  expect(screen.queryByRole("button", { name: "작업 정보" })).not.toBeInTheDocument();
  expect(document.querySelector(`.${detailStyles.header}`)!.parentElement!.tagName).toBe("ARTICLE");
});

test("an_instruction_of_the_parent_is_not_mine", async () => {
  await mount({}, chatTask("c"), { ...history, items: [{ ...history.items[0]!, byParent: true }] });
  expect(screen.getByText("맡긴 대화의 지시")).toBeInTheDocument();
  expect(screen.queryByText("나")).toBeNull();
});

test("a child request updates the strip and its marked tool without a request card in the parent", async () => {
  const tool = call("child_status");
  if (tool.body.kind === "tool") tool.body.status = "running";
  const wire = await mount({ turn: answers, delegates: true }, chatTask("c"), {
    ...history,
    items: [...history.items, { ...tool, position: 2, open: true, turn: answers.id }],
  });
  await waitFor(() => expect(wire.requests("agents.children")).toHaveLength(1));
  await act(async () => wire.reply("agents.children", group(child("waiting", 1, { request: 3 }))));
  expect(await screen.findByText("맡긴 작업 확인 · 검토")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "요청 보기" })).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /허용/ })).toBeNull();
  expect(screen.getByRole("log")).toHaveTextContent("처음");
});
