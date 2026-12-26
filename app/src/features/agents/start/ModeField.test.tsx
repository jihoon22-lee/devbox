import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ChatSupport } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { chatReady, profiles } from "../test-fixtures";
import { useAgentsUi } from "../ui";
import { ModeField } from "./ModeField";
import { emptyForm, openStart, pickTool, radio, startButton } from "./start-chat";
import { useStartDraft } from "./startDraft";

beforeEach(emptyForm);
afterEach(() => useAgentsUi.getState().setCreating(false));

const CHAT = "Devbox에서 지시하고 답을 봅니다.";
const TERMINAL = "도구의 터미널 화면에서 직접 씁니다.";
const RIGHTS = "대화에는 명령에 적은 권한이 아니라 Devbox가 정한 권한을 씁니다.";
const KEPT = "명령에 적은 나머지 권한은 대화에서도 그대로 씁니다.";
const UNREAD = "명령에서 쓰이지 않는 선택지를 알아내지 못했습니다.";

test("while the tool is asked neither way is chosen and both can be", async () => {
  await openStart(null);
  expect(screen.getByText("도구를 확인하는 중…")).toBeInTheDocument();
  for (const way of ["대화", "터미널"] as const) {
    expect(radio(way)).not.toBeChecked();
    expect(radio(way)).toBeEnabled();
  }
});

test.each([
  ["terminal", { state: "terminal", message: "폴더 확인 실패" }, "터미널", ["폴더 확인 실패"], false],
  ["ready", chatReady(), "대화", [CHAT], false],
  ["unsupported", { state: "unsupported" }, "터미널", ["Claude Code는 아직 터미널로만 시작할 수 있습니다."], false],
  [
    "missing",
    { state: "missing", command: "codex" },
    "대화",
    ["codex 명령을 찾을 수 없습니다. 설정 → 앱 진단 → 환경 점검에서 설치 방법을 확인하세요."],
    true,
  ],
  [
    "old",
    { state: "old", version: "0.1.0", needs: "0.2.0" },
    "대화",
    ["대화에는 Claude Code 0.2.0 이상이 필요합니다. 지금은 0.1.0입니다."],
    true,
  ],
  [
    "signed out",
    { state: "signIn" },
    "대화",
    ["Claude Code에 로그인하지 않았습니다. 터미널에서 로그인한 뒤 [다시 확인]을 누르세요."],
    true,
  ],
  [
    "failed",
    { state: "failed", message: "config: <bad>" },
    "대화",
    ["Claude Code를 대화로 열지 못했습니다.", "config: <bad>"],
    true,
  ],
] satisfies [string, ChatSupport, "대화" | "터미널", string[], boolean][])(
  "an answer of %s is said and decides the first way",
  async (_, support, way, texts, blocks) => {
    await openStart(support);
    await waitFor(() => expect(radio(way)).toBeChecked());
    for (const text of texts) expect(screen.getByText(text)).toBeInTheDocument();
    expect(startButton().hasAttribute("disabled")).toBe(blocks);
    expect(radio("대화").hasAttribute("disabled")).toBe(
      support.state === "unsupported" || support.state === "terminal",
    );
    expect(screen.queryByRole("button", { name: "다시 확인" }) !== null).toBe(blocks);
    // A tool that is not ready is never exchanged for the terminal: the user chooses.
    if (blocks) {
      await userEvent.click(radio("터미널"));
      expect(startButton()).toBeEnabled();
    }
  },
);

const SANDBOX = { name: "--sandbox", rights: true };
const SEARCH = { name: "--search", rights: false };
const PROFILE = { name: "--profile", rights: false };

test.each([
  ["codex", "an option about rights", [SANDBOX], "터미널", "명령의 --sandbox은 대화에서 쓰이지 않습니다.", RIGHTS],
  [
    "codex",
    "other options",
    [SEARCH, PROFILE],
    "대화",
    "명령의 --search, --profile은 대화에서 쓰이지 않습니다.",
    undefined,
  ],
  ["codex", "a command that cannot be read", null, "터미널", UNREAD, RIGHTS],
  // Claude Code goes on with what else the command says of rights: nothing is said that does not hold.
  ["claude", "an option about rights", [SANDBOX], "터미널", "명령의 --sandbox은 대화에서 쓰이지 않습니다.", RIGHTS],
  ["claude", "other options", [SEARCH], "대화", "명령의 --search은 대화에서 쓰이지 않습니다.", KEPT],
  ["claude", "a command that cannot be read", null, "터미널", UNREAD, undefined],
] as const)("a_limited_command_starts_in_the_terminal: %s, %s", async (profile, _, ignored, way, text, rights) => {
  await openStart(chatReady({ ignored: ignored && [...ignored] }), { prompt: "p", profile });
  await waitFor(() => expect(radio(way)).toBeChecked());
  expect(screen.getByText(text)).toBeInTheDocument();
  for (const said of [RIGHTS, KEPT]) expect(screen.queryByText(said) !== null).toBe(said === rights);
  expect(screen.getByText(way === "대화" ? CHAT : TERMINAL)).toBeInTheDocument();
});

test("a version the tool did not say is not told", async () => {
  await openStart({ state: "old", version: "", needs: "2.1.357" });
  expect(await screen.findByText("대화에는 Claude Code 2.1.357 이상이 필요합니다.")).toBeInTheDocument();
});

test("a question that fails chooses the terminal, says why and can be asked again", async () => {
  const { wire } = await openStart(null);
  await act(async () => wire.fail("agents.capabilities"));
  await waitFor(() => expect(radio("터미널")).toBeChecked());
  expect(radio("대화")).toBeEnabled();
  expect(screen.getByText(messageText("internal"))).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "다시 확인" })).toBeInTheDocument();
  expect(screen.queryByText("도구를 확인하는 중…")).not.toBeInTheDocument();
});

test("[다시 확인] asks the tool afresh and its answer takes the old one's place", async () => {
  const { wire } = await openStart({ state: "signIn" });
  await screen.findByRole("button", { name: "다시 확인" });
  wire.capabilities = chatReady();
  await userEvent.click(screen.getByRole("button", { name: "다시 확인" }));
  await waitFor(() => expect(screen.getByText(CHAT)).toBeInTheDocument());
  expect(wire.requests("agents.capabilities").map((m) => m.params)).toEqual([
    { profile: "claude" },
    { profile: "claude", fresh: true },
  ]);
  expect(startButton()).toBeEnabled();
});

test.each(["none", "codex"] as const)("what a registered tool says it can do is told: %s", (hooks) => {
  const support = chatReady({ version: "1.2.0", support: [["resume", "yes"]] });
  const rest = { blocked: false, asking: false, checking: false, failed: false, recheck: vi.fn() };
  const state = { support, error: null, mode: "chat" as const, ...rest };
  const profile = { ...profiles[1]!, id: "goose", label: "Goose", hooks };
  render(<ModeField state={state} profile={profile} disabled={false} onPick={vi.fn()} />);
  for (const text of ["도구가 밝힌 버전: 1.2.0", "도구가 밝힌 기능: 재개"])
    expect(screen.queryByText(text) !== null).toBe(hooks === "none");
});

test("another tool is asked about itself, and the former tool's late answer changes nothing", async () => {
  const { wire } = await openStart(null, { prompt: "p", profile: "codex" });
  await pickTool("Claude Code");
  await waitFor(() => expect(wire.requests("agents.capabilities")).toHaveLength(2));
  const [codex, claude] = wire.requests("agents.capabilities");
  expect([codex!.params, claude!.params]).toEqual([{ profile: "codex" }, { profile: "claude" }]);
  await act(async () =>
    wire.deliver({
      type: "response",
      id: claude!.id,
      result: chatReady({ ignored: [{ name: "--sandbox", rights: true }] }),
    }),
  );
  await waitFor(() => expect(radio("터미널")).toBeChecked());
  await act(async () => wire.deliver({ type: "response", id: codex!.id, result: chatReady() }));
  expect(radio("터미널")).toBeChecked();
});

test("only a way chosen by hand is kept in the draft, and another tool drops it", async () => {
  const first = await openStart(chatReady());
  await userEvent.type(screen.getByLabelText("지시문"), "p");
  await waitFor(() => expect(radio("대화")).toBeChecked());
  expect(useStartDraft.getState().draft).toBeDefined();
  expect(useStartDraft.getState().draft?.mode).toBeUndefined();
  await userEvent.click(radio("터미널"));
  first.view.unmount();
  await openStart(chatReady());
  await waitFor(() => expect(radio("터미널")).toBeChecked());
  await pickTool("Codex");
  await waitFor(() => expect(radio("대화")).toBeChecked());
  expect(JSON.parse(localStorage.getItem("devbox.startDraft")!).state.draft).not.toHaveProperty("mode");
});

test("review: the registered connection test shows the exact command during the probe", async () => {
  const tool = { ...profiles[0]!, hooks: "none" as const, acp: ["goose", "a  b", "x\u202e", 'a"b', ""] };
  await openStart(null, undefined, true, [tool]);
  expect(screen.getByText(/연결 시험/)).toBeVisible();
  expect(screen.getByText("이 대화의 명령").parentElement?.textContent).toContain(
    '"goose"\n"a  b"\n"x\\u{202e}"\n"a\\"b"\n""',
  );
});

test.each([false, true])(
  "review: Pi warns during a delayed probe and waits for a visible answer, chosen=%s",
  async (chosen) => {
    const pi = { ...profiles[0]!, id: "pi", hooks: "pi" as const, label: "Pi" };
    const { wire } = await openStart(null, { prompt: "hi", profile: "pi" }, true, [pi]);
    const warning = /Pi에는 실행 전에 묻는 방식이 없습니다/;
    expect(screen.getByText(warning)).toBeVisible();
    if (chosen) await userEvent.click(radio("대화"));
    await userEvent.click(startButton());
    expect(wire.starts()).toHaveLength(0);
    await act(async () => wire.reply("agents.capabilities", chatReady()));
    expect(await screen.findByText(CHAT)).toBeVisible();
    expect(screen.getByText(warning)).toBeVisible();
    expect(wire.starts()).toHaveLength(0);
    await waitFor(() => expect(wire.starts()).toHaveLength(1), { timeout: 3000 });
    expect(wire.starts()[0]).toMatchObject({ mode: "chat", prompt: "hi" });
  },
);

test.each([null, "--"])("review: terminal omp explains manual input only without promptArg %s", async (promptArg) => {
  const omp = { ...profiles[0]!, id: "omp", hooks: "omp" as const, label: "omp", promptArg };
  await openStart(chatReady(), { prompt: "hi", profile: "omp" }, true, [omp]);
  await waitFor(() => expect(radio("대화")).toBeChecked());
  const warning = /첫 지시를 터미널에 직접 입력/;
  expect(screen.queryByText(warning)).toBeNull();
  await userEvent.click(radio("터미널"));
  expect(!!screen.queryByText(warning)).toBe(promptArg === null);
});

test.each(["pi", "omp"] as const)("a deferred model check allows a %s chat to reach folder consent", async (hooks) => {
  const tool = { ...profiles[0]!, id: hooks, hooks, label: hooks, command: "env PI_CODING_AGENT_DIR=/other " + hooks };
  const { wire } = await openStart(
    chatReady({ models: null, version: null, worked: null }),
    { prompt: "configured", profile: hooks },
    true,
    [tool],
  );
  await waitFor(() => expect(radio("대화")).toBeChecked());
  await waitFor(() => expect(startButton()).toBeEnabled(), { timeout: 3000 });
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1), { timeout: 3000 });
  expect(wire.starts()[0]).toMatchObject({ mode: "chat", profile: hooks, prompt: "configured" });
});
