import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ChatSupport } from "../../../rpc/gen/rpc";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { projects } from "../../projects/test-wire";
import { AgentCommands } from "../AgentCommands";
import { AgentDataProvider } from "../AgentData";
import { chatReady, chatTask, profiles, task } from "../test-fixtures";
import { type AgentDraft, useAgentsUi } from "../ui";
import { choose, lastChoice, rememberChoice, type StartChoice } from "./choices";
import { StartSettings } from "./StartSettings";
import { emptyForm, openStart, pickProject, pickTool, radio, startButton } from "./start-chat";
import { StartWire } from "./start-wire";
import { type StartDraft, useStartDraft } from "./startDraft";

const MODELS = [
  { value: "a", label: "모델 A", efforts: ["low", "high"], isDefault: true },
  { value: "b", label: "모델 B", efforts: ["low"], isDefault: false },
];
const PERMISSIONS = [
  { value: "ask", label: "묻고 실행", note: "명령마다 먼저 묻습니다" },
  { value: "all", label: "모두 허용", note: "묻지 않고 씁니다" },
];
const lists = (over = {}) => chatReady({ models: MODELS, permissions: PERMISSIONS, ...over });

beforeEach(emptyForm);
afterEach(() => {
  act(() => useAgentsUi.getState().setCreating(false));
  useStartDraft.getState().clear();
});

const instruction = () => screen.getByLabelText("지시문");
const summary = () => screen.getByText("자세히").closest("summary")!;
const unfold = () => summary().closest("details")!.open || fireEvent.click(summary());
const field = (name: string) => screen.getByRole("button", { name: new RegExp(`^${name} `) });
const values = () => ["모델", "추론 수준", "권한"].map((name) => field(name).textContent);
async function pick(name: string, option: string) {
  await userEvent.click(field(name));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: option }));
}
async function send(wire: StartWire, count = 1) {
  await userEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(count));
  return wire.starts().at(-1)!;
}
/** The dialog with a tool that is chosen, each with an answer of its own. */
async function openWith(support: Record<string, ChatSupport>, filled?: AgentDraft) {
  const opened = await openStart(null, filled);
  opened.wire.answers["agents.capabilities"] = ({ profile }) => ({ result: support[String(profile)] });
  const asked = opened.wire.request("agents.capabilities", 0);
  const { profile } = asked.params as { profile: string };
  await act(async () => opened.wire.deliver({ type: "response", id: asked.id, result: support[profile] }));
  return opened;
}

test("a_changed_tool_never_gets_the_values_of_another", async () => {
  const { wire, view } = await openWith({ codex: lists(), claude: lists() }, { prompt: "p", profile: "codex" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  unfold();
  await pick("모델", "모델 B");
  await pick("권한", "모두 허용");
  await pickTool("Claude Code");
  await waitFor(() => expect(startButton()).toBeEnabled());
  expect(values()).toEqual(Array(3).fill("도구 설정대로"));
  expect(await send(wire)).toMatchObject({ profile: "claude", mode: "chat" });
  expect(wire.starts()[0]).not.toHaveProperty("settings");
  // Refused, so the form is still there.
  await act(async () => wire.fail("agents.start"));
  await pickTool("Codex");
  expect(values()).toEqual(["모델 B", "도구 설정대로", "모두 허용"]);
  const second = await send(wire, 2);
  expect(second).toMatchObject({ profile: "codex", settings: { model: "b", permission: "all" } });
  view.unmount();
});

test("a late answer of one tool changes nothing for another", async () => {
  const { wire } = await openStart(null, { prompt: "p", profile: "codex" });
  await pickTool("Claude Code");
  await waitFor(() => expect(wire.requests("agents.capabilities")).toHaveLength(2));
  const [codex, claude] = wire.requests("agents.capabilities");
  const only = lists({ models: [{ value: "c", label: "모델 C", efforts: [], isDefault: true }] });
  await act(async () => wire.deliver({ type: "response", id: claude!.id, result: only }));
  await waitFor(() => expect(radio("대화")).toBeChecked());
  unfold();
  await pick("모델", "모델 C 기본");
  await act(async () => wire.deliver({ type: "response", id: codex!.id, result: lists({ models: [MODELS[1]!] }) }));
  expect(values()).toEqual(["모델 C", "도구 설정대로", "도구 설정대로"]);
  await userEvent.click(field("모델"));
  expect(screen.getAllByRole("menuitemradio").map((item) => item.textContent)).toEqual([
    "도구 설정대로",
    "모델 C 기본",
  ]);
});

test("the_next_new_task_is_empty", async () => {
  const wire = new StartWire({});
  wire.capabilities = chatReady();
  const lone = { ...chatTask("n"), title: "빌드 고치기" };
  wire.answers["projects.list"] = () => ({ result: { rev: "1", items: projects } });
  wire.answers["agents.profiles"] = () => ({ result: { items: profiles } });
  wire.answers["agents.list"] = () => ({ result: { rev: "1", items: [] } });
  wire.answers["agents.start"] = () => ({ result: lone });
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>
        <AgentCommands />
      </AgentDataProvider>
    </RpcProvider>,
  );
  const open = () => fireEvent.keyDown(window, { code: "KeyN", ctrlKey: true, shiftKey: true });
  open();
  await userEvent.type(await screen.findByLabelText("지시문"), "빌드 고치기");
  await waitFor(() => expect(radio("대화")).toBeChecked());
  const first = await send(wire);
  expect(first).toMatchObject({ prompt: "빌드 고치기", title: null });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  open();
  expect(await screen.findByLabelText("지시문")).toHaveValue("");
  await waitFor(() => expect(startButton()).toBeEnabled());
  const sent = wire.sent.length;
  const second = await send(wire, 2);
  expect(second.prompt).toBe("");
  expect(second.requestId).not.toBe(first.requestId);
  // Nothing goes to the task that was started before.
  const later = wire.sent.slice(sent).filter((message) => !/\.(list|get|capabilities)$/.test(String(message.method)));
  expect(later.filter((message) => JSON.stringify(message.params ?? null).includes('"n"'))).toEqual([]);
});

test("a_wide_permission_is_read_without_opening", async () => {
  rememberChoice(undefined, "claude", { model: "b", permission: "all" });
  const { wire } = await openStart(lists(), { prompt: "p" });
  await waitFor(() => expect(summary()).toHaveTextContent("모델 모델 B · 추론 수준 도구 설정대로 · 권한 모두 허용"));
  expect(summary().closest("details")).not.toHaveAttribute("open");
  expect(await send(wire)).toMatchObject({ settings: { model: "b", permission: "all" } });
});

test("a_value_that_is_gone_stops_the_start", async () => {
  const stored = { ...draft(), profile: "claude", prompt: "p" };
  useStartDraft.getState().save({ ...stored, ...choose(stored, "claude", { mode: "chat", permission: "old" }) });
  const { wire } = await openStart(null);
  // What the tool lists is not known yet.
  expect(startButton()).toBeEnabled();
  await act(async () => wire.reply("agents.capabilities", lists()));
  const words = "old는 지금 고를 수 없습니다. 다시 고르세요.";
  expect(await screen.findByText(words)).toBeInTheDocument();
  expect(summary().closest("details")).toHaveAttribute("open");
  expect(field("권한")).toHaveAccessibleDescription(words);
  expect(field("권한")).toHaveTextContent("old");
  expect(startButton()).toBeDisabled();
  fireEvent.keyDown(instruction(), { key: "Enter", ctrlKey: true });
  expect(wire.starts()).toEqual([]);
  await pick("권한", "묻고 실행");
  expect(screen.queryByText(words)).toBeNull();
  expect(await send(wire)).toMatchObject({ settings: { permission: "ask" } });
});

test.each<[string, ChatSupport | "failed"]>([
  ["the tool could not be asked", "failed"],
  ["the tool did not tell its models", lists({ models: null })],
])("an_unread_list_still_sends_a_narrow_permission: %s", async (_, support) => {
  // The conversation was never pressed: it followed from the tool's answer.
  const first = await openStart(lists(), { prompt: "p" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  unfold();
  await pick("권한", "묻고 실행");
  first.view.unmount();

  const { wire } = await openStart(null);
  await act(async () =>
    support === "failed" ? wire.fail("agents.capabilities") : wire.reply("agents.capabilities", support),
  );
  await waitFor(() => expect(startButton()).toBeEnabled());
  expect(summary()).toHaveTextContent(support === "failed" ? "권한 ask" : "권한 묻고 실행");
  expect(screen.queryByText(/지금 고를 수 없습니다/)).toBeNull();
  expect(await send(wire)).toMatchObject({ mode: "chat", settings: { permission: "ask" } });
});

test("a permission that is gone stops the start also where no models were told", async () => {
  const stored = { ...draft(), profile: "claude", prompt: "p" };
  useStartDraft.getState().save({ ...stored, ...choose(stored, "claude", { mode: "chat", permission: "ask" }) });
  const { wire } = await openStart(lists({ models: null, permissions: [] }));
  expect(await screen.findByText("ask는 지금 고를 수 없습니다. 다시 고르세요.")).toBeInTheDocument();
  expect(startButton()).toBeDisabled();
  expect(wire.starts()).toEqual([]);
});

test("the last values go with their way, also when the tool cannot be asked the next time", async () => {
  const first = await openStart(lists(), { prompt: "p" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  unfold();
  await pick("권한", "묻고 실행");
  await send(first.wire);
  await act(async () => first.wire.reply("agents.start", task("t")));
  await waitFor(() => expect(useStartDraft.getState().draft).toBeUndefined());
  first.view.unmount();

  const { wire } = await openStart(null, { prompt: "q" });
  await act(async () => wire.fail("agents.capabilities"));
  await waitFor(() => expect(startButton()).toBeEnabled());
  expect(summary()).toHaveTextContent("권한 ask");
  expect(await send(wire)).toMatchObject({ mode: "chat", settings: { permission: "ask" } });
});

test("a terminal in a project keeps no permission of another place", async () => {
  rememberChoice(undefined, "claude", { mode: "chat", permission: "all" });
  useStartDraft.getState().save(draft({ kind: "project", projectId: "a", prompt: "p" }));
  const { wire } = await openStart(lists());
  await userEvent.click(radio("터미널"));
  expect(summary()).not.toHaveTextContent("권한");
  await send(wire);
  await act(async () => wire.reply("agents.start", task("t")));
  await waitFor(() => expect(localStorage.getItem("devbox.startChoices.a")).toBe('{"claude":{"mode":"cli"}}'));
});

function draft(over: Partial<StartDraft> = {}): StartDraft {
  return {
    requestId: "r",
    kind: "managed",
    path: "",
    projectId: null,
    profile: null,
    prompt: "",
    title: "",
    baseBranch: "",
    branch: null,
    ...over,
  };
}

const PLACES = [
  ["managed", "독립 폴더"],
  ["directory", "폴더 선택"],
  ["project", "프로젝트"],
  ["worktree", "작업 폴더"],
] as const;
test.each(PLACES.flatMap(([kind, name]) => (["chat", "cli"] as const).map((mode) => [name, mode, kind] as const)))(
  "project_fields_are_only_for_a_project: %s, %s",
  async (name, mode, kind) => {
    useStartDraft.getState().save(draft({ kind, path: "/home/me/x", projectId: "a", prompt: "p" }));
    const { wire } = await openStart(lists(), undefined, false);
    const rules = kind === "project" || kind === "worktree";
    wire.answers["projects.prompts"] = () => ({ result: { items: [{ name: "고치기", body: "고쳐 줘" }] } });
    await act(async () => wire.reply("projects.list", { rev: "1", items: projects }));
    await userEvent.click(radio(mode === "chat" ? "대화" : "터미널"));
    unfold();
    expect(screen.getByRole("radio", { name })).toBeChecked();
    // Everywhere the same.
    for (const label of ["도구", "지시문", "제목"]) expect(screen.getByLabelText(label)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "폴더 바꾸기" }) !== null).toBe(kind === "directory");
    if (rules) expect(await screen.findByRole("button", { name: "템플릿: 고치기" })).toBeEnabled();
    else expect(screen.queryByRole("button", { name: /템플릿/ })).toBeNull();
    for (const label of ["모델", "추론 수준", "권한"])
      expect(screen.queryByRole("button", { name: new RegExp(`^${label} `) }) !== null).toBe(mode === "chat");
    expect(/권한/.test(summary().textContent!)).toBe(mode === "chat");
    for (const label of ["기준 브랜치", "브랜치 이름"])
      expect(screen.queryByLabelText(label) !== null).toBe(kind === "worktree");
  },
);

test("a_place_keeps_its_own_last_values", async () => {
  rememberChoice(undefined, "claude", { mode: "chat", permission: "ask" });
  rememberChoice("b", "claude", { mode: "chat", permission: "all", model: "b" });
  useStartDraft.getState().save(draft({ kind: "project", projectId: "a", prompt: "p" }));
  const { wire } = await openStart(lists());
  await waitFor(() => expect(summary()).toHaveTextContent("권한 묻고 실행"));
  await pickProject("family");
  await waitFor(() => expect(summary()).toHaveTextContent("모델 모델 B · 추론 수준 도구 설정대로 · 권한 모두 허용"));
  // What was chosen here holds in every place.
  unfold();
  await pick("추론 수준", "낮음 low");
  await pickProject("devbox");
  await waitFor(() => expect(values()).toEqual(["도구 설정대로", "낮음", "묻고 실행"]));
  await send(wire);
  await act(async () => wire.reply("agents.start", task("t")));
  const own = { mode: "chat", effort: "low", permission: "ask" };
  await waitFor(() => expect(lastChoice("a", "claude")).toEqual(own));
  expect(Object.keys(JSON.parse(localStorage.getItem("devbox.startChoices.a")!))).toEqual(["claude"]);
  expect(lastChoice(undefined, "claude")).toEqual({ mode: "chat", permission: "ask" });
  expect(lastChoice("b", "claude")).toEqual({ mode: "chat", permission: "all", model: "b" });
});

test("another project empties the branches of the first", async () => {
  const branches = { baseBranch: "main", branch: "agent/x" };
  useStartDraft.getState().save(draft({ kind: "worktree", projectId: "a", prompt: "p", ...branches }));
  const { wire } = await openStart(lists());
  expect(screen.getByLabelText("기준 브랜치")).toHaveValue("main");
  await userEvent.click(screen.getByRole("radio", { name: "작업 폴더" }));
  await pickProject("family");
  await waitFor(() => expect(screen.getByLabelText("기준 브랜치")).toHaveValue(""));
  await waitFor(() => expect(startButton()).toBeEnabled());
  expect(await send(wire)).toMatchObject({ target: { projectId: "b", baseBranch: null, branch: null } });
});

test("a model without the chosen effort empties it, and the permission stays", async () => {
  await openStart(lists(), { prompt: "p" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  unfold();
  await pick("추론 수준", "높음 high");
  await pick("권한", "묻고 실행");
  await userEvent.click(field("모델"));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: "모델 B 추론은 도구 설정대로" }));
  expect(values()).toEqual(["모델 B", "도구 설정대로", "묻고 실행"]);
  await pick("모델", "모델 A 기본");
  expect(values()).toEqual(["모델 A", "도구 설정대로", "묻고 실행"]);
});

test("a terminal takes no values, and they are there again for a conversation", async () => {
  const { wire } = await openStart(lists(), { prompt: "p" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  unfold();
  await pick("권한", "묻고 실행");
  await userEvent.click(radio("터미널"));
  expect(screen.queryByRole("button", { name: /^권한 / })).toBeNull();
  const sent = await send(wire);
  expect(sent).toMatchObject({ mode: "cli" });
  expect(sent).not.toHaveProperty("settings");
  await act(async () => wire.fail("agents.start"));
  await userEvent.click(radio("대화"));
  expect(field("권한")).toHaveTextContent("묻고 실행");
});

test.each(["connection_lost", "result_unknown"])(
  "a lost start (%s) keeps the same values through the database lookup",
  async (code) => {
    const { wire, view } = await openStart(lists(), { prompt: "p" });
    await waitFor(() => expect(radio("대화")).toBeChecked());
    unfold();
    await pick("권한", "묻고 실행");
    const first = await send(wire);
    await act(async () =>
      wire.deliver({
        type: "response",
        id: wire.request("agents.start", -1).id,
        error: { code },
      }),
    );
    await waitFor(() => expect(startButton()).toBeEnabled());
    expect(useStartDraft.getState().draft).toMatchObject({ sent: "chat", sentSettings: { permission: "ask" } });
    view.unmount();
    const again = await openStart(lists({ permissions: [PERMISSIONS[1]!] }));
    await waitFor(() => expect(startButton()).toBeEnabled());
    expect(await send(again.wire)).toEqual(first);
    expect(again.wire.requests("agents.started")).toHaveLength(1);
  },
);

test("a start pressed while the tool is asked goes with the values that were shown, or not at all", async () => {
  rememberChoice(undefined, "claude", { mode: "chat", permission: "ask" });
  const first = await openStart(null, { prompt: "p" });
  expect(summary()).toHaveTextContent("권한 ask");
  await userEvent.click(startButton());
  expect(first.wire.starts()).toEqual([]);
  await act(async () => first.wire.reply("agents.capabilities", lists()));
  await waitFor(() => expect(first.wire.starts()).toHaveLength(1));
  expect(first.wire.starts()[0]).toMatchObject({ settings: { permission: "ask" } });
  first.view.unmount();

  useStartDraft.getState().clear();
  const second = await openStart(null, { prompt: "p" });
  await userEvent.click(startButton());
  await act(async () => second.wire.reply("agents.capabilities", lists({ permissions: [PERMISSIONS[1]!] })));
  await waitFor(() => expect(summary()).toHaveTextContent("권한 도구 설정대로"));
  expect(startButton()).toBeEnabled();
  expect(second.wire.starts()).toEqual([]);
});

const ONLY_TERMINAL: ChatSupport = { state: "unsupported" };
const LIMITED = lists({ ignored: [{ name: "--sandbox", rights: true }] });
describe("a held start goes on only in the way it was pressed for", () => {
  const kept = { permission: "ask" };
  test.each<[string, StartChoice, ChatSupport, object]>([
    ["the way and the values are those shown", { mode: "chat", ...kept }, lists(), { mode: "chat", settings: kept }],
    ["only the values were shown, and they are used", kept, lists(), { mode: "chat", settings: kept }],
    ["nothing was shown, and it is a conversation", {}, lists(), { mode: "chat" }],
    ["nothing was shown, and it is a terminal", {}, ONLY_TERMINAL, { mode: "cli" }],
  ])("it goes on: %s", async (_, last, support, sent) => {
    rememberChoice(undefined, "claude", last);
    const { wire } = await openStart(null, { prompt: "p" });
    await userEvent.click(startButton());
    expect(wire.starts()).toEqual([]);
    await act(async () => wire.reply("agents.capabilities", support));
    await waitFor(() => expect(wire.starts()).toHaveLength(1));
    expect(wire.starts()[0]).toMatchObject(sent);
    expect("settings" in wire.starts()[0]!).toBe("settings" in sent);
  });

  const alone = "Claude Code는 아직 터미널로만 시작할 수 있습니다.";
  const own = "도구의 터미널 화면에서 직접 씁니다.";
  test.each<[string, StartChoice, ChatSupport, string]>([
    ["a conversation with a permission", { mode: "chat", ...kept }, ONLY_TERMINAL, alone],
    ["a conversation without values", { mode: "chat" }, ONLY_TERMINAL, alone],
    ["values, and the tool has no conversation", kept, ONLY_TERMINAL, alone],
    ["no values and an unseen rights warning", {}, LIMITED, own],
    ["values, and the command's rights would be lost", kept, LIMITED, own],
  ])("it is dropped where a terminal comes of %s", async (_, last, support, said) => {
    rememberChoice(undefined, "claude", last);
    const { wire } = await openStart(null, { prompt: "p" });
    await userEvent.click(startButton());
    await act(async () => wire.reply("agents.capabilities", support));
    await waitFor(() => expect(radio("터미널")).toBeChecked());
    expect(screen.getByText(said).closest('[role="status"]')).toBeInTheDocument();
    expect(startButton()).toBeEnabled();
    expect(wire.starts()).toEqual([]);
    // Pressed again, it is for what is shown now.
    const sent = await send(wire);
    expect(sent).toMatchObject({ mode: "cli" });
    expect(sent).not.toHaveProperty("settings");
  });
});

describe("the answer first says that a conversation leaves out rights of the command", () => {
  const rights = "대화에는 명령에 적은 권한이 아니라 Devbox가 정한 권한을 씁니다.";
  test.each<[string, StartChoice]>([
    ["alone", { mode: "chat" }],
    ["with values", { mode: "chat", permission: "ask" }],
  ])("a last conversation does not go out unseen: %s", async (_, last) => {
    rememberChoice(undefined, "claude", last);
    const { wire } = await openStart(null, { prompt: "p" });
    await userEvent.click(startButton());
    await act(async () => wire.reply("agents.capabilities", LIMITED));
    expect((await screen.findByText(rights)).closest('[role="status"]')).toBeInTheDocument();
    expect(startButton()).toBeEnabled();
    expect(wire.starts()).toEqual([]);
    // It has been read now.
    expect(radio("대화")).toBeChecked();
    expect(await send(wire)).toMatchObject({ mode: "chat" });
  });

  test("a chosen conversation still waits for review of newly reported rights", async () => {
    const stored = { ...draft(), profile: "claude", prompt: "p" };
    useStartDraft.getState().save({ ...stored, ...choose(stored, "claude", { mode: "chat", permission: "ask" }) });
    const { wire } = await openStart(null);
    await userEvent.click(startButton());
    expect(wire.starts()).toEqual([]);
    await act(async () => wire.reply("agents.capabilities", LIMITED));
    await screen.findByText(rights);
    expect(wire.starts()).toEqual([]);
    expect(await send(wire)).toMatchObject({ mode: "chat", settings: { permission: "ask" } });
  });

  test("a start pressed while the same words were already there goes out", async () => {
    rememberChoice(undefined, "claude", { mode: "chat" });
    const { wire } = await openStart(LIMITED, { prompt: "p" });
    await screen.findByText(rights);
    // Asked once more, with the former answer still in view.
    wire.capabilities = null;
    await pickTool("Codex");
    await pickTool("Claude Code");
    await userEvent.click(startButton());
    expect(wire.starts()).toEqual([]);
    await act(async () => wire.reply("agents.capabilities", LIMITED));
    await waitFor(() => expect(wire.starts()).toHaveLength(1));
  });
});

test("a start in another window changes no value of an open form", async () => {
  await openStart(lists(), { prompt: "p" });
  await waitFor(() => expect(summary()).toHaveTextContent("권한 도구 설정대로"));
  rememberChoice(undefined, "claude", { permission: "all" });
  await userEvent.type(instruction(), "!");
  expect(summary()).toHaveTextContent("권한 도구 설정대로");
});

test("a value the daemon refuses opens the fields, and another choice takes the refusal away", async () => {
  const { wire } = await openStart(lists(), { prompt: "p" });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  unfold();
  await pick("권한", "묻고 실행");
  fireEvent.click(summary());
  await send(wire);
  const error = { code: "agents.setting_unknown", detail: { key: "permission" } };
  await act(async () => wire.deliver({ type: "response", id: wire.request("agents.start", -1).id, error }));
  expect(await screen.findByText(/지금은 쓸 수 없는 값입니다/)).toBeInTheDocument();
  expect(summary().closest("details")).toHaveAttribute("open");
  await pick("권한", "모두 허용");
  expect(screen.queryByText(/지금은 쓸 수 없는 값입니다/)).toBeNull();
});

test("a tool the user registered has the same fields, with what it does not offer said", async () => {
  const mount = (support: ChatSupport | undefined) => {
    const props = { support, choice: {}, disabled: false, onChoose: vi.fn() };
    return render(<StartSettings tool="registered:goose" {...props} />);
  };
  const whys = () => ["모델", "추론 수준", "권한"].map((name) => field(name).getAttribute("aria-description"));
  const own = "이 도구의 권한은 도구 자신의 설정을 따릅니다. Devbox는 도구가 묻는 것만 보입니다.";
  const first = mount(chatReady({ models: null }));
  expect(whys()).toEqual([
    "도구가 모델 목록을 알려 주면 고를 수 있습니다.",
    "이 모델이 받는 추론 수준을 아직 모릅니다.",
    own,
  ]);
  first.unmount();
  const second = mount(chatReady({ models: MODELS }));
  expect(whys()).toEqual([null, null, own]);
  second.unmount();
  mount(undefined);
  expect(whys()).toEqual(Array(3).fill("도구를 확인한 뒤에 고를 수 있습니다."));
});

test("nothing can be changed while the request is on its way", async () => {
  render(<StartSettings tool="claude" support={lists()} choice={{}} disabled onChoose={vi.fn()} />);
  expect(field("권한")).toHaveAttribute("aria-disabled", "true");
  await userEvent.click(field("권한"));
  await userEvent.keyboard("{Enter}");
  expect(screen.queryByRole("menu")).toBeNull();
});

test("nothing to choose says why, and there is a way back from a value", async () => {
  const stored = { ...draft(), profile: "claude", prompt: "p" };
  useStartDraft.getState().save({ ...stored, ...choose(stored, "claude", { mode: "chat", model: "m\u202e" }) });
  await openStart(lists({ models: [], permissions: [] }));
  // Characters that turn the words around are shown by their number.
  await waitFor(() => expect(summary()).toHaveTextContent("모델 m\\u{202e} · "));
  await userEvent.click(field("권한"));
  const why = "이 대화에서는 권한을 바꿀 수 없습니다. 도구 설정대로 실행합니다.";
  expect(within(await screen.findByRole("menu")).getByText(why)).toBeInTheDocument();
  await userEvent.keyboard("{Escape}");
  await pick("모델", "도구 설정대로");
  expect(startButton()).toBeEnabled();
});

test("a delegated target uses 선택 even in empty model and locked permission menus", async () => {
  render(
    <StartSettings
      parent="reads"
      tool="opencode"
      support={chatReady({ models: null })}
      choice={{}}
      disabled={false}
      onChoose={vi.fn()}
    />,
  );
  for (const key of ["모델", "권한"]) {
    await userEvent.click(field(key));
    const menu = await screen.findByRole("menu");
    expect(menu).toHaveTextContent("선택");
    expect(menu).not.toHaveTextContent(/고르|고를/);
    await userEvent.keyboard("{Escape}");
  }
});
