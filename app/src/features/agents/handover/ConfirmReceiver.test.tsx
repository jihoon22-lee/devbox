import { act, cleanup, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { trustPreview } from "../../projects/trust-fixtures";
import { rememberChoice } from "../start/choices";
import { emptyForm, openStart, pickTool, radio } from "../start/start-chat";
import { useStartDraft } from "../start/startDraft";
import { chatReady, chatTask, profiles } from "../test-fixtures";
import { useAgentsUi } from "../ui";

beforeEach(emptyForm);
afterEach(() => {
  cleanup();
  useAgentsUi.getState().setCreating(false);
});

const yes = () => screen.getByLabelText("이 도구와 위치에 위의 글 전체를 보냅니다");
const send = () => screen.getByRole("button", { name: "확인 후 보내기" });
const input = () => screen.getByLabelText("지시문");
const filled = {
  prompt: "정리한 글",
  profile: "codex",
  kind: "directory" as const,
  path: "/work",
  handover: { from: "c" },
};
const support = chatReady({
  models: [
    { value: "a", label: "모델 A", efforts: ["low", "high"], isDefault: true },
    { value: "b", label: "모델 B", efforts: ["low"], isDefault: false },
  ],
  permissions: [{ value: "ask", label: "묻고 실행", note: "" }],
});
async function open() {
  const result = await openStart(support, filled);
  result.wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  return result;
}
async function pick(name: string, option: string) {
  await userEvent.click(screen.getByRole("button", { name: new RegExp("^" + name + " ") }));
  await userEvent.click(await screen.findByRole("menuitemradio", { name: option }));
}
test("only the chosen receiver is probed, and Claude file words are shown without editing", async () => {
  const prompt = "답변 @/tmp/파일";
  const { wire } = await openStart(support, { ...filled, profile: "claude", prompt });
  expect(await screen.findByText(/Claude Code가 이 파일을 읽을 수 있습니다/)).toHaveTextContent("@/tmp/파일");
  expect(input()).toHaveValue(prompt);
  expect(wire.requests("agents.capabilities").map((row) => row.params)).toEqual([{ profile: "claude" }]);
  await pickTool("Codex");
  expect(screen.queryByText(/Claude Code가 이 파일/)).toBeNull();
  expect(wire.requests("agents.capabilities").map((row) => row.params)).toEqual([
    { profile: "claude" },
    { profile: "codex" },
  ]);
});

test("a_changed_receiver_needs_a_new_yes", async () => {
  const { wire } = await open();
  const agree = () => {
    fireEvent.click(yes());
    expect(send()).not.toHaveAttribute("aria-disabled", "true");
  };
  const blocked = () => {
    expect(yes()).not.toBeChecked();
    expect(send()).toHaveAttribute("aria-disabled", "true");
    fireEvent.click(send());
    fireEvent.keyDown(input(), { key: "Enter", ctrlKey: true });
    fireEvent.keyUp(input(), { key: "Enter" });
    expect(wire.starts()).toHaveLength(0);
  };
  agree();
  await pickTool("Claude Code");
  blocked();
  await pickTool("Codex");
  await waitFor(() => expect(radio("대화")).toBeChecked());
  blocked();
  fireEvent.click(screen.getByText("자세히"));
  agree();
  await pick("모델", "모델 B");
  blocked();
  agree();
  await pick("추론 수준", "낮음 low");
  blocked();
  agree();
  fireEvent.click(screen.getByLabelText("독립 폴더"));
  blocked();
  agree();
  await pick("권한", "묻고 실행");
  blocked();
  agree();
  fireEvent.change(input(), { target: { value: filled.prompt + "!" } });
  blocked();
  agree();
  fireEvent.click(radio("터미널"));
  blocked();
  fireEvent.click(radio("대화"));
  blocked();
});

const custom = {
  ...profiles[0]!,
  id: "my-profile",
  label: "같은 이름",
  command: "/local/tool --secret=hidden",
  hooks: "none" as const,
  acp: ["chat-tool", "--token", "hidden"],
  promptArg: "--prompt",
};
test("the receiving program and profile are unambiguous without option values", async () => {
  const tools = [custom, { ...custom, id: "other-profile" }];
  await openStart(support, { ...filled, profile: custom.id }, true, tools);
  const line = await screen.findByText(/받는 도구/);
  expect(line).toHaveTextContent("my-profile");
  expect(line).toHaveTextContent("chat-tool");
  expect(line).not.toHaveTextContent("hidden");
  fireEvent.click(radio("터미널"));
  expect(line).toHaveTextContent("/local/tool");
  expect(line).not.toHaveTextContent(/hidden|chat-tool/);
});

test.each([
  ['"/mnt/c/Program Files/Tools/agent" --prompt hidden', "/mnt/c/Program Files/Tools/agent"],
  ["'/home/사용자/내 도구 (1)' --key=hidden", "/home/사용자/내 도구 (1)"],
  ["/home/jihoon/도구/agent --key hidden", "/home/jihoon/도구/agent"],
  ['KEY="hidden value" /도구/agent\u202e --prompt hidden', "/도구/agent\\u{202e}"],
  ["$(hidden) --prompt secret", "실행 프로그램 확인 안 됨"],
  ["first --key hidden | next", "실행 프로그램 확인 안 됨"],
])("the terminal confirmation identifies only the literal program (#%#)", async (command, expected) => {
  await openStart(support, { ...filled, profile: custom.id }, true, [{ ...custom, command }]);
  const line = await screen.findByText(/받는 도구/);
  fireEvent.click(radio("터미널"));
  expect(line).toHaveTextContent("my-profile");
  expect(line).toHaveTextContent(expected);
  expect(line).not.toHaveTextContent(/hidden|secret|KEY=|--prompt|--key/);
});
test("a changed canonical project folder needs fresh consent", async () => {
  const { wire } = await openStart(support, { ...filled, kind: "project", projectId: "a" });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  wire.answers["projects.trust_preview"] = () => ({
    result: trustPreview("a", { requiresApproval: false, canonicalPath: "/redirected" }),
  });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(screen.getByText(/받는 도구/)).toHaveTextContent("/redirected"));
  expect(yes()).not.toBeChecked();
  expect(wire.starts()).toHaveLength(0);
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
});
test("the branch name is read-only while sending", async () => {
  const { wire } = await openStart(support, { ...filled, kind: "worktree", projectId: "a", branch: "task" });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  await waitFor(() => expect(radio("대화")).toBeChecked());
  fireEvent.click(screen.getByText("자세히"));
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(screen.getByLabelText("브랜치 이름")).toHaveAttribute("readonly");
});
test("a replacement in the profile cache beats an outstanding mask reply", async () => {
  const { wire, qc } = await open();
  delete wire.answers["secrets.mask"];
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  await act(async () => {
    qc.setQueryData(["agents.profiles", {}], { items: [{ ...profiles[1]!, command: "new-tool" }] });
    wire.reply("secrets.mask", { text: filled.prompt, count: 0 });
  });
  await waitFor(() => expect(yes()).not.toBeChecked());
  expect(wire.starts()).toHaveLength(0);
});
test("a profile refresh blocks sending and a changed command clears approval", async () => {
  const { wire } = await open();
  fireEvent.click(yes());
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(2));
  expect(send()).toHaveAttribute("aria-disabled", "true");
  fireEvent.keyDown(input(), { key: "Enter", ctrlKey: true });
  await act(async () =>
    wire.reply("agents.profiles", { items: [{ ...profiles[1]!, command: "codex --mode=changed" }] }),
  );
  await waitFor(() => expect(yes()).not.toBeChecked());
  expect(wire.starts()).toHaveLength(0);
});

test.each(["omp", "antigravity"] as const)("no terminal without a first instruction for %s", async (hooks) => {
  rememberChoice(undefined, "codex", { mode: "cli" });
  const { wire } = await openStart(support, filled, true, [{ ...profiles[1]!, hooks }]);
  await waitFor(() => expect(radio("대화")).toBeChecked());
  expect(radio("터미널")).toHaveAttribute("aria-disabled", "true");
  expect(screen.getByText("이 도구는 터미널에서 첫 지시를 받지 않습니다")).toBeVisible();
  fireEvent.click(radio("터미널"));
  expect(radio("대화")).toBeChecked();
  expect(wire.starts()).toHaveLength(0);
});

test.each(["omp", "antigravity"] as const)(
  "a terminal that accepts the first instruction gets exactly the reviewed text for %s",
  async (hooks) => {
    const draft =
      hooks === "antigravity" ? { ...filled, kind: "worktree" as const, projectId: "a", branch: "task" } : filled;
    const { wire } = await openStart(support, draft, true, [
      { ...profiles[1]!, hooks, promptArg: hooks === "omp" ? "" : null },
    ]);
    wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
    await waitFor(() => expect(radio("대화")).toBeChecked());
    fireEvent.click(radio("터미널"));
    expect(radio("터미널")).toBeChecked();
    fireEvent.change(input(), { target: { value: "본문\n\n" } });
    fireEvent.click(yes());
    fireEvent.click(send());
    await waitFor(() => expect(input()).toHaveValue("본문"));
    expect(yes()).not.toBeChecked();
    expect(wire.starts()).toHaveLength(0);
    fireEvent.click(yes());
    fireEvent.click(send());
    await waitFor(() => expect(wire.starts()).toHaveLength(1));
    expect(wire.starts()[0]).toMatchObject({ prompt: "본문", mode: "cli" });
    if (hooks === "antigravity") expect(screen.getByLabelText("브랜치 이름")).toHaveAttribute("readonly");
  },
);

test("a tool without either way keeps the handover", async () => {
  const { wire } = await openStart({ state: "unsupported" }, filled, true, [{ ...profiles[1]!, hooks: "none" }]);
  await screen.findByText(/다른 도구를 고르세요/);
  fireEvent.click(yes());
  fireEvent.click(send());
  expect(input()).toHaveValue(filled.prompt);
  expect(wire.starts()).toHaveLength(0);
});

test.each(["locked", "changed"])("a restored handover checks the current secret store: %s", async (state) => {
  useStartDraft
    .getState()
    .save({ ...filled, requestId: "saved", baseBranch: "", branch: null, title: "", projectId: null });
  const { wire } = await openStart(support);
  wire.answers["secrets.mask"] = () =>
    state === "locked" ? { error: { code: "secrets_locked" } } : { result: { text: "가린 글", count: 1 } };
  await waitFor(() => expect(radio("대화")).toBeChecked());
  fireEvent.click(yes());
  fireEvent.click(send());
  if (state === "locked") await screen.findByText(/비밀 저장소가 잠겨 있어/);
  else {
    await waitFor(() => expect(input()).toHaveValue("가린 글"));
    expect(yes()).not.toBeChecked();
  }
  expect(wire.starts()).toHaveLength(0);
});
test("cancel_leaves_nothing", async () => {
  const { wire } = await open();
  fireEvent.change(input(), { target: { value: "수정" } });
  fireEvent.click(yes());
  fireEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(useStartDraft.getState().draft).toBeUndefined();
  expect(wire.starts()).toHaveLength(0);
});

test("handover excludes profiles that change the folder or resume a session", async () => {
  const { qc, wire } = await open();
  act(() => {
    qc.setQueryData(["agents.profiles", {}], { items: profiles, handoverBlocked: ["claude"] });
  });
  await screen.findByText(/다른 폴더나 대화/);
  act(() => screen.getByRole("combobox", { name: "도구" }).focus());
  await userEvent.keyboard("{Enter}");
  await screen.findByRole("listbox");
  expect(screen.queryByRole("option", { name: "Claude Code" })).toBeNull();
  await userEvent.keyboard("{Escape}");
  expect(wire.requests("agents.capabilities")).toHaveLength(1);
});
test("terminal handover separately confirms loading folder settings", async () => {
  const { qc, wire } = await open();
  act(() => {
    qc.setQueryData(["agents.profiles", {}], { items: profiles, terminalFolderWarning: ["codex"] });
  });
  fireEvent.click(radio("터미널"));
  await screen.findByRole("checkbox", { name: /폴더의 도구 설정/ });
  fireEvent.click(yes());
  fireEvent.click(send());
  expect(send()).toHaveAttribute("aria-disabled", "true");
  const allow = screen.getByRole("checkbox", { name: /폴더의 도구 설정/ });
  fireEvent.click(allow);
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toMatchObject({ handover: true, mode: "cli", confirmFolderSettings: true });
});
test.each(["found", "missing", "changed", "locked", "lookup failed"])(
  "an uncertain handover is reconciled first: %s",
  async (result) => {
    useStartDraft
      .getState()
      .save({ ...filled, requestId: "unsure", baseBranch: "", branch: null, title: "", projectId: null, sent: "chat" });
    const { wire, created } = await openStart(support);
    wire.answers["agents.started"] = () =>
      result === "lookup failed"
        ? { error: { code: "internal" } }
        : { result: result === "found" ? { id: "existing", same: true } : null };
    wire.answers["secrets.mask"] = ({ text }) =>
      result === "locked"
        ? { error: { code: "secrets_locked" } }
        : { result: { text: result === "changed" ? "가린 글" : text, count: Number(result === "changed") } };
    await waitFor(() => expect(radio("대화")).toBeChecked());
    fireEvent.click(yes());
    fireEvent.click(send());
    await waitFor(() => expect(wire.requests("agents.started")).toHaveLength(1));
    expect(wire.request("agents.started").params).toMatchObject({
      requestId: "unsure",
      prompt: filled.prompt,
      handover: true,
    });
    if (result === "found") expect(created).toHaveBeenCalledWith("existing");
    if (result === "missing") expect(wire.starts()[0]).toMatchObject({ requestId: "unsure", handover: true });
    if (result === "changed") {
      await waitFor(() => expect(input()).toHaveValue("가린 글"));
      expect(yes()).not.toBeChecked();
    }
    if (result === "locked") await screen.findByText(/비밀 저장소가 잠겨 있어/);
    expect(wire.starts()).toHaveLength(Number(result === "missing"));
    expect(wire.requests("secrets.mask")).toHaveLength(result === "found" || result === "lookup failed" ? 0 : 1);
  },
);

test.each(["cli", "chat"] as const)("a lookup miss rechecks current receiver support for %s", async (sent) => {
  useStartDraft
    .getState()
    .save({ ...filled, requestId: "lost", baseBranch: "", branch: null, title: "", projectId: null, sent });
  const { wire } = await openStart({ state: "unsupported" }, undefined, true, [{ ...profiles[1]!, hooks: "none" }]);
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  await waitFor(() => expect(yes()).not.toHaveAttribute("aria-disabled", "true"));
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.requests("agents.started")).toHaveLength(1));
  await waitFor(() => expect(useStartDraft.getState().draft?.sent).toBeUndefined());
  expect(wire.starts()).toHaveLength(0);
  expect(input()).toHaveValue(filled.prompt);
});

test("a handover checks masking again after a trust question", async () => {
  const { wire } = await openStart(support, { ...filled, kind: "project", projectId: "a" });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  delete wire.answers["projects.trust_preview"];
  await waitFor(() => expect(radio("대화")).toBeChecked());
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  wire.answers["secrets.mask"] = () => ({ result: { text: "새로 가린 글", count: 1 } });
  await act(async () => wire.reply("projects.trust_preview", trustPreview("a", { requiresApproval: false })));
  await waitFor(() => expect(input()).toHaveValue("새로 가린 글"));
  expect(wire.starts()).toEqual([]);
});
test("a_lost_answer_does_not_start_twice", async () => {
  const { wire } = await open();
  fireEvent.click(yes());
  fireEvent.click(send());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  await act(async () => wire.close());
  await screen.findByText("시작했는지 확인하지 못했습니다. 다시 누르면 먼저 확인합니다.");
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.client.state).toBe("ready"));
  expect(yes()).toBeChecked();
  await act(async () => wire.reply("agents.profiles", { items: profiles }));
  await waitFor(() => expect(send()).not.toHaveAttribute("aria-disabled", "true"));
  fireEvent.keyDown(input(), { key: "Enter", ctrlKey: true });
  await waitFor(() => expect(wire.starts()).toHaveLength(2));
  expect(wire.starts()[1]).toEqual(wire.starts()[0]);
  expect(wire.requests("agents.started")).toHaveLength(1);
  expect(wire.requests("secrets.mask")).toHaveLength(2);
  expect(wire.starts()[1]).toMatchObject({
    requestId: expect.any(String),
    prompt: filled.prompt,
    target: { kind: "directory", path: "/work" },
  });
});

test("a secret added in the start form must be reviewed again after masking", async () => {
  const { wire } = await open();
  wire.answers["secrets.mask"] = () => ({ result: { text: "가린 글", count: 1 } });
  fireEvent.change(input(), { target: { value: "바뀐 글" } });
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.requests("secrets.mask")).toHaveLength(1));
  await waitFor(() => expect(input()).toHaveValue("가린 글"));
  expect(yes()).not.toBeChecked();
  expect(wire.starts()).toHaveLength(0);
  expect(localStorage.getItem("devbox.startDraft") ?? "").not.toContain("바뀐 글");
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]?.prompt).toBe("가린 글");
});

test("a late start never clears a different draft in storage", async () => {
  const { wire } = await open();
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  const changed = { ...useStartDraft.getState().draft!, prompt: "다른 창에서 쓴 글" };
  const saved = JSON.stringify({ state: { draft: changed }, version: 0 });
  localStorage.setItem("devbox.startDraft", saved);
  await act(async () => wire.reply("agents.start", chatTask("other")));
  expect(localStorage.getItem("devbox.startDraft")).toBe(saved);
});

test("the form rechecks consent after a project trust lookup", async () => {
  const { wire } = await openStart(support, { ...filled, kind: "project", projectId: "a" });
  wire.answers["secrets.mask"] = ({ text }) => ({ result: { text, count: 0 } });
  delete wire.answers["projects.trust_preview"];
  await waitFor(() => expect(radio("대화")).toBeChecked());
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  fireEvent.change(input(), { target: { value: "신뢰 확인 중에 바꾼 글" } });
  expect(yes()).not.toBeChecked();
  await act(async () => wire.reply("projects.trust_preview", trustPreview("a", { requiresApproval: false })));
  expect(wire.starts()).toHaveLength(0);
  expect(input()).toHaveValue("신뢰 확인 중에 바꾼 글");
});

test("a_failed_start_keeps_the_text", async () => {
  const { wire, view } = await open();
  fireEvent.click(yes());
  fireEvent.click(send());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  await act(async () => wire.fail("agents.start"));
  await screen.findByText("다시 시도");
  expect(input()).toHaveValue(filled.prompt);
  expect(useStartDraft.getState().draft?.handover).toEqual(filled.handover);
  view.unmount();
  await openStart(support);
  expect(yes()).not.toBeChecked();
  expect(send()).toHaveAttribute("aria-disabled", "true");
});
