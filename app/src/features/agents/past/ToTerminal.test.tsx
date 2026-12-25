import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { useParts } from "../chat/parts/parts";
import { forgetCheck } from "../chat/recordCheck";
import { forgetWindow } from "../chat/submission";
import { row, turn } from "../chat/test-composer";
import { fakeClock } from "../chat/test-layout";
import { mountTab } from "../chat/test-tab";
import { sizedList } from "../chat/testing";
import { forgetChanges } from "../chat/useConfigure";
import { draftOf, useDrafts } from "../detail/drafts";
import { MissingTask } from "../detail/MissingTask";
import { task } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { pastText } from "./carryText";
import { MoveNotices, useMoves } from "./MoveNotices";

beforeEach(() => {
  sizedList({ width: 800, height: 600, row: 100 });
  forgetWindow();
  forgetChanges();
  forgetCheck("c");
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {} });
  useParts.setState({ parts: {} });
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
const move = "터미널로 옮기기";
const button = (name: string) => screen.getByRole("button", { name });
async function item() {
  fireEvent.keyDown(button("대화 메뉴"), { key: "Enter" });
  return screen.findByRole("menuitem", { name: /터미널에서 계속/ });
}
async function ask() {
  fireEvent.click(await item());
  await screen.findByText("이 대화를 터미널로 옮길까요?");
}
test("a_move_to_the_terminal_is_off_while_it_answers", async () => {
  const wire = await mountTab({ turn });
  const choice = await item();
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
  await ask();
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
    confirmed: "running",
    stopRunning: true,
  });
});

test("the first instruction must be accepted", async () => {
  await mountTab(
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
      more: false,
    },
    false,
    "아직 지시 없음",
  );
  expect(await item()).toHaveTextContent("첫 지시를 보낸 뒤에 옮길 수 있습니다.");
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
  await ask();
  const dialog = screen.getByRole("dialog");
  for (const text of [
    "전송 예약 2개",
    "작성칸의 그림 2개",
    "모두 허용",
    "터미널 시작 명령에 넣을 권한은 읽기만",
    "다시 받지 못",
  ])
    expect(dialog).toHaveTextContent(text);
  fireEvent.click(button(move));
  await waitFor(() => expect(wire.requests("agents.to_terminal")).toHaveLength(1));
  expect(wire.request("agents.to_terminal").params).toEqual({ id: "c", generation: 1, stopRunning: false });
  await act(async () => wire.fail("agents.to_terminal"));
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
  expect(JSON.parse(localStorage.getItem("devbox.agentParts")!)).not.toHaveProperty("c");
  expect(screen.getByText(/\/help 한국어/)).toHaveTextContent("예약");
  expect(useAgentsUi.getState().detailTabs.c).toBe("terminal");
  fireEvent.click(button("안내 닫기"));
  expect(screen.queryByText(/\/help 한국어/)).toBeNull();
});

test.each(["omp", "codex"])("the_way_back_says_to_close_the_terminal", async (tool) => {
  await mountTab({ tool });
  await ask();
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
