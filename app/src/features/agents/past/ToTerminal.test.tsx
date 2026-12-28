import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useParts } from "../chat/parts/parts";
import { addFiles, uploadsOf } from "../chat/parts/upload";
import { useQueueEdits } from "../chat/queueEditing";
import { forgetCheck } from "../chat/recordCheck";
import { forgetWindow, returning } from "../chat/submission";
import { row, turn } from "../chat/test-composer";
import { fakeClock } from "../chat/test-layout";
import { mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { forgetChanges } from "../chat/useConfigure";
import { draftOf, latestDraft, storeEdit, useDrafts } from "../detail/drafts";
import { MissingTask } from "../detail/MissingTask";
import { addQuote } from "../quotes/addQuote";
import { hashOf } from "../quotes/quote";
import { chatTask, conversation, task } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { pastText } from "./carryText";
import { MoveNotices, useMoves } from "./MoveNotices";
import { RecoverMove } from "./RecoverMove";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  forgetWindow();
  forgetChanges();
  forgetCheck("c");
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {} });
  useParts.setState({ parts: {} });
  useQueueEdits.setState({ edits: {} });
  useMoves.setState({ notices: [] });
});
afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

test("a deleted popout can be closed", async () => {
  const wire = new ProjectWire();
  const close = vi.spyOn(window, "close").mockImplementation(() => {});
  render(
    <RpcProvider client={wire.client}>
      <MissingTask id="gone" popout query={{ error: new RpcError("agents.not_found"), refetch: vi.fn() }} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(1));
  await act(async () => wire.reply("agents.deleted", { ids: ["gone"] }));
  await screen.findByText("기록을 지운 작업입니다.");
  fireEvent.click(button("닫기"));
  expect(close).toHaveBeenCalledOnce();
});
test("a native agent popout asks to close only itself", async () => {
  const wire = new ProjectWire();
  const invoke = vi.fn().mockResolvedValue(undefined);
  render(
    <RpcProvider client={wire.client}>
      <MissingTask id="gone" popout query={{ error: new RpcError("agents.not_found"), refetch: vi.fn() }} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.deleted")).toHaveLength(1));
  await act(async () => wire.reply("agents.deleted", { ids: ["gone"] }));
  vi.stubGlobal("__TAURI_INTERNALS__", { invoke, metadata: { currentWindow: { label: "popout-agent-1234" } } });
  try {
    fireEvent.click(button("닫기"));
    expect(invoke.mock.calls[0]?.[0]).toBe("agent_popout_close");
    expect(invoke.mock.calls[0]?.[1] ?? {}).toEqual({});
  } finally {
    vi.unstubAllGlobals();
  }
});

test.each(["", "줄임"])("a shortened shared draft wins before a late reply: %s", (shared) => {
  useDrafts.getState().set("c", "줄임 전에 쓴 글");
  localStorage.setItem("devbox.agentDrafts", JSON.stringify({ state: { text: { c: shared } }, version: 0 }));
  expect(latestDraft("c")).toBe(shared);
});
const move = "터미널로 옮기기";
const button = (name: string) => screen.getByRole("button", { name });
const plan = { generation: 1, settingsVersion: 0, used: true, rights: [], rightsKnown: true, plan: "first" };
async function item(wire: ProjectWire, over: object = {}) {
  fireEvent.keyDown(button("대화 메뉴"), { key: "Enter" });
  const option = await screen.findByRole("menuitem", { name: /터미널에서 계속/ });
  await waitFor(() => expect(wire.requests("agents.terminal_plan")).toHaveLength(1));
  await act(async () => wire.reply("agents.terminal_plan", { ...plan, ...over }));
  return option;
}
async function ask(wire: ProjectWire, over: object = {}) {
  fireEvent.click(await item(wire, over));
  await screen.findByText("이 대화를 터미널로 옮길까요?");
}
test("a terminal plan unable to exclude folder settings needs its own consent", async () => {
  const wire = await mountTab({ tool: "claude" });
  await ask(wire, { folderSettings: "confirm" });
  fireEvent.click(button(move));
  expect(wire.requests("agents.to_terminal")).toHaveLength(0);
  fireEvent.click(screen.getByRole("checkbox", { name: /폴더의 도구 설정/ }));
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
});
test("profile options are named even without a chosen level", async () => {
  const wire = await mountTab({ tool: "codex" });
  await ask(wire, { rights: ["--dangerously-bypass-approvals-and-sandbox"], currentPermission: "read-only" });
  expect(screen.getByRole("dialog")).toHaveTextContent(
    "프로필의 명령에 든 --dangerously-bypass-approvals-and-sandbox도 터미널에서 적용됩니다",
  );
});

test("an unlisted return still has a way to the recovery question", async () => {
  returning("c", "lost", "돌려받을 글");
  forgetWindow();
  const wire = await mountTab();
  const option = await item(wire);
  expect(option).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(screen.getByRole("menuitem", { name: "예약 목록으로 가기" }));
  await waitFor(() => expect(screen.getByRole("region", { name: "예약 목록" })).toHaveFocus());
});

const edit = { instruction: "w", original: "처음", text: "다른 창에서 고친 글" };
test("the press rereads another window's changed edit", async () => {
  const wire = await mountTab();
  await ask(wire);
  storeEdit("c", edit);
  fireEvent.click(button(move));
  await screen.findByText("예약 목록으로 가기");
  expect(wire.requests("agents.to_terminal")).toHaveLength(0);
  fireEvent.click(button("예약 목록으로 가기"));
  expect(await screen.findByDisplayValue(edit.text)).toBeVisible();
});
test("an edit and a recovery question arriving during a move stay in the window", async () => {
  const wire = await mountTab();
  await ask(wire);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  wire.show(<MoveNotices />);
  storeEdit("c", edit);
  returning("c", "lost", "돌려받을 글");
  await act(async () => wire.reply("agents.to_terminal", { task: task("c"), withdrawn: [] }));
  expect(await screen.findByText(/다른 창에서 고친 글/)).toBeVisible();
  expect(screen.getByText(/돌려받을 글/)).toBeVisible();
});
test("a refused picture beside a queued row needs recovery before moving", async () => {
  const wire = await mountTab({
    queue: {
      items: [row("x"), row("r", { state: "refused", content: { type: "text", text: "인용", images: ["picture"] } })],
      direct: null,
      paused: null,
    },
  });
  const choice = await item(wire);
  expect(choice).toHaveAttribute("aria-disabled", "true");
  expect(choice).toHaveTextContent("초안으로 되돌리기");
});

test("a_move_to_the_terminal_is_off_while_it_answers", async () => {
  const wire = await mountTab({ turn });
  const choice = await item(wire);
  for (const next of [
    { turn },
    { stopping: 1 },
    { interrupting: true },
    { requests: [2] },
    { queue: { items: [row("w", { state: "unknown" as const })], direct: null, paused: null } },
  ]) {
    await wire.become(next);
    expect(choice).toHaveAttribute("aria-disabled", "true");
    expect(choice.textContent).not.toBe("터미널에서 계속");
  }
  await wire.become({});
  expect(choice).not.toHaveAttribute("aria-disabled", "true");
});
test("a move waits for confirmation of what is still running", async () => {
  const wire = await mountTab();
  const clock = fakeClock();
  await ask(wire);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.to_terminal").id,
      error: {
        code: "agents.work_running",
        detail: { state: "running", turn: false, items: ["작업 이름"], known: true, total: 1 },
      },
    }),
  );
  await screen.findByText("작업 이름");
  await clock.later();
  fireEvent.click(button("모두 끝내고 터미널로 옮기기"));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(2));
  expect(wire.request("agents.to_terminal", 1).params).toEqual({
    id: "c",
    generation: 1,
    plan: "first",
    reservations: [],
    confirmed: "running",
    stopRunning: true,
  });
  await act(async () =>
    wire.deliver({
      type: "response",
      id: wire.request("agents.to_terminal", 1).id,
      error: { code: "agents.state_changed", detail: {} },
    }),
  );
  await waitFor(() => expect(wire.requests("agents.terminal_plan")).toHaveLength(2));
  await act(async () => wire.reply("agents.terminal_plan", { ...plan, plan: "second", rights: ["--sandbox"] }));
  await screen.findByText(/--sandbox/);
  expect(wire.requests("agents.to_terminal")).toHaveLength(2);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(3));
  expect(wire.request("agents.to_terminal", 2).params).toEqual({
    id: "c",
    generation: 1,
    plan: "second",
    reservations: [],
    stopRunning: false,
  });
});

test("the first instruction must be accepted", async () => {
  const wire = await mountTab(
    {},
    undefined,
    {
      items: [
        {
          position: 1,
          atMs: 1,
          turn: null,
          open: false,
          body: { kind: "answer", questions: [], text: "아직 지시 없음" },
          part: 0,
          shown: null,
        },
      ],
      change: 1,
      more: true,
    },
    false,
    "아직 지시 없음",
  );
  expect(await item(wire, { used: false })).toHaveTextContent("첫 지시를 보낸 뒤에 옮길 수 있습니다.");
});

test("a move waits for an attached text to be inserted or removed", async () => {
  const wire = await mountTab();
  await ask(wire);
  act(() =>
    addFiles(wire.client, chatTask("c"), conversation("c").features, [new File(["not masked yet"], "one.txt")]),
  );
  await waitFor(() => expect(uploadsOf("c")[0]?.text).toBe("not masked yet"));
  await act(async () => {
    fireEvent.click(button(move));
  });
  expect(wire.requests("agents.to_terminal")).toHaveLength(0);
  expect(button(move)).toHaveAttribute("aria-disabled", "true");
  expect(screen.getByRole("dialog")).toHaveTextContent("글로 넣기");
  expect(draftOf("c").text).toBe("");
  expect(uploadsOf("c")).toHaveLength(1);
});
test.each(["pending", "images"])("a move rereads shared %s before the storage event", async (field) => {
  const wire = await mountTab();
  await ask(wire);
  const image = { id: "late", name: "late.png", mime: "image/png", size: 3 };
  localStorage.setItem(
    "devbox.agentParts",
    JSON.stringify({ c: { images: [], pending: [], quotes: [], [field]: [image] } }),
  );
  await act(async () => {
    fireEvent.click(button(move));
  });
  expect(wire.requests("agents.to_terminal")).toHaveLength(0);
  expect(await screen.findByText(field === "pending" ? /그림을 올린 뒤/ : /작성칸의 그림 1개/)).toBeVisible();
});
test("pictures that arrive after confirmation are reported and quotes become text", async () => {
  const wire = await mountTab();
  await ask(wire);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  wire.show(<MoveNotices />);
  act(() =>
    useParts.getState().change("c", (now) => ({
      ...now,
      images: [{ id: "late", name: "one", mime: "image/png", size: 1 }],
      quotes: [{ id: "q", atMs: 1, text: "가린 글", masked: 1, source: { kind: "file", path: "a" }, note: "의견" }],
    })),
  );
  await act(async () => wire.reply("agents.to_terminal", { task: task("c"), withdrawn: [] }));
  expect(screen.getByRole("region", { name: "터미널로 옮긴 결과" })).toHaveTextContent(/그림 1개/);
  expect(draftOf("c").text).toContain("가린 글");
  expect(draftOf("c").text).toContain("의견");
  expect(useParts.getState().parts.c).toBeUndefined();
});
test("a terminal move labels known and newly changed quotes and unreadable arrivals", async () => {
  const wire = await mountTab();
  const first = {
    id: "a",
    text: "옛 글",
    atMs: 1,
    masked: 0,
    hash: await hashOf("옛 글"),
    source: { kind: "file" as const, task: "c", path: "a", from: 1, to: 1 },
    note: "의견",
  };
  act(() =>
    useParts.getState().change("c", (now) => ({
      ...now,
      quotes: [
        { ...first, changed: "changed" },
        { ...first, id: "b", source: { ...first.source, path: "b" } },
      ],
    })),
  );
  await ask(wire);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  await act(async () => wire.reply("agents.to_terminal", { task: task("c"), withdrawn: [] }));
  await waitFor(() => expect(wire.requests("folders.open")).toHaveLength(1));
  await act(async () => wire.reply("folders.open", { id: "v" }));
  await waitFor(() => expect(wire.requests("folders.read").length).toBeGreaterThan(0));
  act(() =>
    useParts.getState().change("c", (now) => ({
      ...now,
      quotes: [...now.quotes, { ...first, id: "late", source: { ...first.source, path: "late" } }],
    })),
  );
  await act(async () => {
    for (const req of wire.requests("folders.read"))
      wire.deliver({ type: "response", id: req.id, result: { text: "새 글" } });
  });
  await waitFor(() => expect(draftOf("c").text).toContain("late 1줄"));
  const words = draftOf("c").text;
  expect(words).toContain("a 1줄 (인용한 때의 내용. 지금은 바뀌었음)");
  expect(words).toContain("b 1줄 (인용한 때의 내용. 지금은 바뀌었음)");
  expect(words).toMatch(/late 1줄 .*견주지 못/);
  expect(words.match(/의견/g)).toHaveLength(3);
});
test("a terminal move waits for a direct quote that has not finished masking", async () => {
  const wire = await mountTab();
  await ask(wire);
  let pending!: ReturnType<typeof addQuote>;
  act(() => {
    pending = addQuote(wire.client, chatTask("c"), {
      source: { kind: "terminal", title: "shell" },
      raw: "기다리는 글",
    });
  });
  await act(async () => {
    fireEvent.click(button(move));
  });
  expect(wire.requests("agents.to_terminal")).toHaveLength(0);
  expect(screen.getByRole("dialog")).toHaveTextContent("비밀");
  const { text } = wire.request("secrets.mask").params as { text: string };
  await act(async () => {
    wire.reply("secrets.mask", { text, count: 0 });
    await pending;
  });
  expect(button(move)).not.toHaveAttribute("aria-disabled", "true");
});
test("a_move_keeps_every_word", async () => {
  const items = [
    row("q", { state: "queued", content: { type: "text", text: "예약", images: ["a"] } }),
    row("w", { state: "queued", content: { type: "command", name: "help", args: "한국어" } }),
  ];
  useDrafts.getState().set("c", "쓰던 글");
  useParts.getState().change("c", () => ({
    images: [{ id: "b", name: "그림", mime: "image/png", size: 1 }],
    pending: [],
    quotes: [{ id: "d", source: { kind: "file", path: "a" }, text: "인용문", note: "", masked: 0, atMs: 0 }],
  }));
  const parts = localStorage.getItem("devbox.agentParts");
  const wire = await mountTab({
    queue: { items, direct: null, paused: "user" },
    tool: "codex",
    chosen: { permission: "full" },
    carried: { permission: "read-only" },
    permissions: [
      { value: "read-only", label: "읽기만", note: "" },
      { value: "full", label: "모두 허용", note: "" },
    ],
  });
  await ask(wire, { chosenPermission: "full", carriedPermission: "read-only" });
  const dialog = screen.getByRole("dialog");
  for (const text of [
    "전송 예약 2개",
    "작성칸의 그림 2개",
    "모두 허용",
    "터미널 시작 명령에 넣을 권한은 읽기만",
    "옮기기 전에 예약한 글을 이 기기에 보관",
  ])
    expect(dialog).toHaveTextContent(text);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  expect(wire.request("agents.to_terminal").params).toEqual({
    id: "c",
    generation: 1,
    plan: "first",
    reservations: [
      ["q", 1],
      ["w", 1],
    ],
    stopRunning: false,
  });
  await act(async () => wire.fail("agents.to_terminal"));
  expect(screen.getByRole("alert")).toHaveTextContent("결과 확인 필요");
  const retry = await screen.findByRole("button", { name: "다시 시도" });
  expect(localStorage.getItem("devbox.agentParts")).toBe(parts);
  expect(draftOf("c").text).toBe("쓰던 글");
  fireEvent.click(retry);
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(2));
  wire.show(<MoveNotices />);
  await act(async () =>
    wire.reply("agents.to_terminal", {
      task: task("c"),
      withdrawn: items.map((x) => x.content),
      carriedPermission: "read-only",
    }),
  );
  await screen.findByText(/터미널 시작 명령에 읽기만/);
  expect(draftOf("c").text).toMatch(/쓰던 글\n\n예약\n\n\/help 한국어\n\n\[인용 1\][\s\S]*인용문/);
  expect(useDrafts.getState().moves.c).toBeUndefined();
  expect(JSON.parse(localStorage.getItem("devbox.agentParts")!)).not.toHaveProperty("c");
  expect(screen.getByText(/\/help 한국어/)).toHaveTextContent("예약");
  expect(useAgentsUi.getState().detailTabs.c).toBe("terminal");
  fireEvent.click(button("안내 닫기"));
  expect(screen.queryByText(/\/help 한국어/)).toBeNull();
});

test.each(["omp", "codex"])("the_way_back_says_to_close_the_terminal", async (tool) => {
  const wire = await mountTab({ tool });
  await ask(wire);
  const dialog = screen.getByRole("dialog");
  expect(dialog).toHaveTextContent(
    "를 닫고 이 작업을 끝낸 뒤 [이어서 하기]를 누르세요. 두 곳에서 함께 쓸 수 없습니다.",
  );
  expect(dialog.textContent?.includes("omp는 터미널에서 이 폴더의 omp 설정을 묻지 않고 쓰고")).toBe(tool === "omp");
  expect(pastText("running", tool)).toContain("그 프로그램을 끝낸 뒤 이어서 하세요.");
});

test("waiting_for_codex_is_said", async () => {
  const wire = await mountTab({ process: "starting", tool: "codex", waitsTool: true });
  expect(await screen.findByText(/Codex가 대화를 놓아주기를 기다립니다/)).toBeVisible();
  expect(screen.getByRole("button", { name: /^전송 예약/ })).toBeVisible();
  await wire.become({ process: "off", tool: "codex", failure: { type: "open", why: { type: "inUse" } } });
  expect(await screen.findByText(/다른 프로그램이 이 대화를 쓰고 있습니다/)).toBeVisible();
  expect(button("재연결")).toBeVisible();
});

test("a move cannot cancel reservations before keeping a durable copy", async () => {
  const items = [row("r", { state: "queued", content: { type: "text", text: "보관할 글" } })];
  const wire = await mountTab({ queue: { items, direct: null, paused: "user" }, tool: "codex" });
  await ask(wire);
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  try {
    fireEvent.click(button(move));
    await act(async () => {});
    expect(wire.requests("agents.to_terminal")).toHaveLength(0);
    expect(screen.getByRole("alert")).toHaveTextContent("저장");
  } finally {
    write.mockRestore();
  }
});

test("a window reopening after a lost move can recover the cancelled text exactly once", async () => {
  const items = [row("r", { state: "queued", content: { type: "text", text: "예약 글" } })];
  useDrafts.getState().set("c", "기존 초안");
  const wire = await mountTab({ queue: { items, direct: null, paused: "user" }, tool: "codex" });
  await ask(wire);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  await act(async () => wire.close());
  expect(await screen.findByText(/결과 확인 필요/)).toBeVisible();
  // The daemon changed the task to CLI before losing its reply. Simulate a
  // reload with no in-memory draft or move.
  wire.show(<RecoverMove id="c" terminal />);
  await act(async () => {
    useDrafts.setState({ text: {}, marks: {}, moves: {}, stamps: {} });
    await useDrafts.persist.rehydrate();
  });
  fireEvent.click(screen.getByText(/결과 확인 필요/));
  expect(screen.getByText("예약 글")).toBeVisible();
  expect(draftOf("c").text).toBe("기존 초안");
  fireEvent.click(button("터미널 초안에 넣기"));
  await waitFor(() => expect(screen.queryByText(/결과 확인 필요/)).toBeNull());
  await act(async () => {
    await useDrafts.persist.rehydrate();
  });
  expect(draftOf("c").text).toBe("기존 초안\n\n예약 글");
  expect(useDrafts.getState().moves.c).toBeUndefined();
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test.each(["refused", "moved"])(
  "a late move reply cannot consume another identical backup, first move %s",
  async (outcome) => {
    const content = { type: "text" as const, text: "같은 예약 글" };
    const items = [row("r", { state: "queued", content })];
    const begin = async () => {
      const wire = await mountTab({ queue: { items, direct: null, paused: "user" }, tool: "codex" });
      await ask(wire);
      fireEvent.click(button(move));
      await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
      return wire;
    };
    const a = await begin();
    a.show(<RecoverMove id="c" terminal={false} />);
    fireEvent.click(screen.getByText(/결과 확인 필요/));
    fireEvent.click(button("보관본만 지우기"));
    await waitFor(() => expect(useDrafts.getState().moves.c).toBeUndefined());
    a.show(null);
    const b = await begin();
    const second = useDrafts.getState().moves.c;
    expect(second).toBeDefined();
    const result = { task: task("c"), withdrawn: [content] };
    await act(async () => {
      if (outcome === "moved") a.reply("agents.to_terminal", result);
      else
        a.deliver({
          type: "response",
          id: a.request("agents.to_terminal").id,
          error: { code: "agents.instruction_changed" },
        });
    });
    expect(useDrafts.getState().moves.c).toEqual(second);
    expect(draftOf("c").text).toBe("");
    if (outcome === "refused") {
      await act(async () => b.reply("agents.to_terminal", result));
      expect(draftOf("c").text).toBe(content.text);
      expect(useDrafts.getState().moves.c).toBeUndefined();
    } else await act(async () => b.fail("agents.to_terminal"));
  },
);
