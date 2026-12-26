import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { trustPreview } from "../projects/trust-fixtures";
import { emptyForm, openStart, pickProject, pickTool, startButton } from "./start/start-chat";
import { readStart, useStartDraft } from "./start/startDraft";
import { chatReady, chatTask, conversation } from "./test-fixtures";
import { useAgentsUi } from "./ui";

beforeEach(emptyForm);
afterEach(() => act(() => useAgentsUi.getState().setCreating(false)));
const support = chatReady({
  support: [["delegation", "yes"]],
  permissions: [
    { value: "read-only", label: "읽기만", note: "읽습니다" },
    { value: "workspace", label: "폴더 안에서 쓰기", note: "고칩니다" },
  ],
  steps: [
    { value: "read-only", parent: "reads", child: "reads" },
    { value: "workspace", parent: "edits", child: "edits" },
  ],
});
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const summary = () => screen.getByText("자세히").closest("summary")!;
async function permission(name: string) {
  await userEvent.click(button(/^권한 /));
  await userEvent.click(await screen.findByRole("menuitemradio", { name }));
}
async function prepared(count = 1) {
  const opened = await openStart(support, {
    profile: "codex",
    prompt: "p",
    kind: "worktree",
    projectId: "a",
    baseBranch: "main",
    chosen: { codex: { permission: "workspace" } },
  });
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(summary());
  await userEvent.click(button("작업 위임 설정…"));
  fireEvent.click(await screen.findByRole("checkbox", { name: "작업 위임 켜기" }));
  for (let i = 0; i < count; i++) {
    fireEvent.click(button("대상 추가"));
    expect(screen.getByRole("radio", { name: "이 대화의 폴더" })).toBeDisabled();
    await permission("폴더 안에서 쓰기");
    fireEvent.click(button("확인"));
  }
  await userEvent.click(button("저장"));
  await waitFor(() => expect(button("작업 위임 설정…")).toHaveFocus());
  return opened;
}
test("delegation_goes_with_the_start", async () => {
  const { wire } = await prepared(2);
  fireEvent.click(summary());
  expect(summary()).toHaveTextContent("작업 위임 켜짐 · 대상 2개");
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  const target = {
    profile: "codex",
    settings: { permission: "workspace" },
    place: { kind: "project", projectId: "a", baseBranch: "main" },
    shared: false,
    confirm: true,
    step: "edits",
  };
  expect(wire.starts()[0]?.delegation).toEqual([
    { ...target, name: "Codex" },
    { ...target, name: "Codex 2" },
  ]);
});
test("another_tool_does_not_get_the_targets", async () => {
  const { wire } = await prepared();
  await pickTool("Claude Code");
  expect(summary()).not.toHaveTextContent("작업 위임 켜짐");
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).not.toHaveProperty("delegation");
  await act(async () => wire.fail("agents.start"));
  await pickTool("Codex");
  await waitFor(() => expect(summary()).toHaveTextContent("작업 위임 켜짐 · 대상 1개"));
});
test("a_narrower_permission_stops_the_start", async () => {
  const { wire } = await prepared();
  for (const name of ["읽기만", "도구 설정대로"]) {
    await permission(name);
    expect(screen.getByText("작업 위임: 대상 1개를 다시 선택하세요")).toBeVisible();
    expect(startButton()).toBeDisabled();
    fireEvent.keyDown(screen.getByLabelText("지시문"), { key: "Enter", ctrlKey: true });
    expect(wire.starts()).toHaveLength(0);
  }
});
test("the_next_new_task_has_it_off", async () => {
  const { wire, view } = await prepared();
  wire.answers["agents.presets"] = () => ({ result: { items: [] } });
  await userEvent.click(button("시작 프로필"));
  await userEvent.click(await screen.findByRole("menuitem", { name: "지금 값을 저장…" }));
  await userEvent.type(await screen.findByRole("textbox", { name: "이름" }), "검토");
  fireEvent.click(button("저장"));
  await waitFor(() => expect(wire.requests("agents.preset_save")).toHaveLength(1));
  expect(JSON.stringify(wire.request("agents.preset_save").params)).not.toMatch(/delegation|shared/);
  await act(async () =>
    wire.reply("agents.preset_save", {
      id: "s",
      name: "검토",
      version: 1,
      profile: "codex",
      mode: "chat",
      settings: { permission: "workspace" },
    }),
  );
  wire.answers["agents.start"] = () => ({ result: chatTask("next") });
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await waitFor(() => expect(useStartDraft.getState().draft).toBeUndefined());
  expect(localStorage.getItem("devbox.startChoices.a")).not.toMatch(/delegation|shared/);
  view.unmount();
  await openStart(support, { profile: "codex", prompt: "" });
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(summary());
  expect(await screen.findByText("작업 위임: 꺼짐")).toBeVisible();
});

function restore() {
  useStartDraft.getState().save({
    requestId: "draft",
    profile: "codex",
    chosen: { codex: { permission: "workspace", mode: "chat" } },
    prompt: "남길 지시",
    title: "",
    projectId: "a",
    kind: "worktree",
    path: "",
    branch: null,
    baseBranch: "main",
    delegation: {
      tool: "codex",
      pairs: [
        {
          profile: "claude",
          name: "검토",
          place: { kind: "project", projectId: "a", baseBranch: "main" },
          settings: { permission: "read-only" },
          confirm: true,
          shared: false,
          step: "reads",
          label: "읽기만",
          note: "읽습니다",
        },
      ],
    },
  });
}
test("restored targets must match the current step and words before start", async () => {
  restore();
  const { wire } = await openStart({
    ...support,
    steps: [
      { value: "workspace", parent: "all", child: "all" },
      { value: "read-only", parent: "reads", child: "all" },
    ],
  });
  expect(await screen.findByText(/대상 1개를 다시 선택/)).toBeVisible();
  expect(startButton()).toBeDisabled();
  await userEvent.click(button(/작업 위임 설정/));
  await userEvent.click(button("다시 확인 검토"));
  expect(await screen.findByText("위임할 때 비교하는 권한: 모두 허용")).toBeVisible();
  fireEvent.click(button("확인"));
  fireEvent.click(button("저장"));
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.starts()[0]?.delegation).toMatchObject([{ step: "all", confirm: true }]));
});
test("a pending project preview freezes the draft and closing cancels that start", async () => {
  const { wire } = await prepared();
  delete wire.answers["projects.trust_preview"];
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.requests("projects.trust_preview")).toHaveLength(1));
  expect(screen.getByLabelText("지시문")).toBeDisabled();
  expect(button(/작업 위임 설정/)).toBeDisabled();
  fireEvent.click(button("닫기"));
  await act(async () => wire.reply("projects.trust_preview", trustPreview("a", { requiresApproval: false })));
  expect(wire.starts()).toHaveLength(0);
});
test("a target stays with its own project until explicitly changed", async () => {
  const { wire } = await prepared();
  await pickProject("family");
  expect(startButton()).toBeDisabled();
  expect(wire.starts()).toHaveLength(0);
  await userEvent.click(button(/작업 위임 설정/));
  await userEvent.click(button(/고치기 Codex/));
  expect(screen.getByText(/현재 대상의 프로젝트.*devbox/)).toBeVisible();
  const project = screen.getByRole("radio", { name: /프로젝트의 새 작업 폴더.*family/ });
  expect(project).not.toBeChecked();
  expect(button("확인")).toBeDisabled();
  fireEvent.click(project);
  fireEvent.change(screen.getByRole("textbox", { name: "기준 브랜치" }), { target: { value: "next" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  fireEvent.click(button("확인"));
  fireEvent.click(button("저장"));
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await waitFor(() =>
    expect(wire.starts()[0]?.delegation).toMatchObject([{ place: { projectId: "b", baseBranch: "next" } }]),
  );
});
test("unlinking the project blocks its target", async () => {
  await prepared();
  fireEvent.click(screen.getByRole("radio", { name: "독립 폴더" }));
  const link = screen.getByRole("combobox", { name: "프로젝트 연결" });
  act(() => link.focus());
  await userEvent.keyboard("{Enter}");
  await userEvent.click(await screen.findByRole("option", { name: "없음" }));
  expect(startButton()).toBeDisabled();
  expect(screen.getByText(/대상 1개를 다시 선택/)).toBeVisible();
});
test("a draft can drop unavailable delegation and start the same chat", async () => {
  restore();
  const { wire } = await openStart({ ...support, support: [["delegation", "unknown"]] });
  fireEvent.click(await screen.findByRole("button", { name: "작업 위임 빼기" }));
  expect(screen.queryByRole("button", { name: /작업 위임 설정/ })).toBeNull();
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.starts()).toHaveLength(1));
  expect(wire.starts()[0]).toMatchObject({ mode: "chat", prompt: "남길 지시", settings: { permission: "workspace" } });
  expect(wire.starts()[0]).not.toHaveProperty("delegation");
});
test("a nested keyboard edit returns focus to add, then settings", async () => {
  await prepared();
  await userEvent.click(button(/작업 위임 설정/));
  const add = button("대상 추가");
  act(() => add.focus());
  await userEvent.keyboard("{Enter}");
  await screen.findByLabelText("이름");
  await userEvent.keyboard("{Escape}");
  await waitFor(() => expect(add).toHaveFocus());
  await userEvent.keyboard("{Escape}");
  await waitFor(() => expect(button(/작업 위임 설정/)).toHaveFocus());
});

test("a changed permission note in a restored target also requires confirmation", async () => {
  restore();
  const { wire } = await openStart({
    ...support,
    permissions: support.permissions.map((p) => ({ ...p, note: "바뀐 설명" })),
  });
  await waitFor(() =>
    expect(wire.requests("agents.capabilities").map((m) => m.params)).toContainEqual({
      profile: "claude",
      fresh: true,
    }),
  );
  expect(startButton()).toBeDisabled();
  await userEvent.click(button(/작업 위임 설정/));
  expect(button("다시 확인 검토")).toBeEnabled();
});
test("a changed step refused at start is on the row and cannot be retried without review", async () => {
  const { wire } = await prepared();
  wire.answers["agents.start"] = () => ({
    error: { code: "agents.pair_invalid", detail: { name: "Codex", why: "changed", folder: null } },
  });
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await screen.findByText(/값이 바뀌었습니다/);
  expect(startButton()).toBeDisabled();
  await userEvent.click(button(/작업 위임 설정/));
  expect(button("다시 확인 Codex")).toBeEnabled();
  expect(button("저장")).toBeDisabled();
});

test.each(["askEveryTime", "launcher"])("a %s refusal keeps both targets editable", async (why) => {
  const { wire } = await prepared(2);
  wire.answers["agents.start"] = () => ({
    error: { code: "agents.pair_invalid", detail: { name: "Codex", why, folder: null } },
  });
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await waitFor(() => expect(readStart()?.delegation?.pairs).toMatchObject([{ problem: why }, { name: "Codex 2" }]));
  await userEvent.click(button(/작업 위임 설정/));
  fireEvent.click(button("고치기 Codex"));
  fireEvent.change(screen.getByRole("textbox", { name: "기준 브랜치" }), { target: { value: "next" } });
  await waitFor(() => expect(button("확인")).toBeEnabled());
  fireEvent.click(button("확인"));
  fireEvent.click(button("저장"));
  await waitFor(() =>
    expect(readStart()?.delegation?.pairs).toMatchObject([{ place: { baseBranch: "next" } }, { name: "Codex 2" }]),
  );
});

test("a missed lookup still requires review of changed permission words", async () => {
  restore();
  useStartDraft.getState().save({ ...readStart()!, sent: "chat", sentSettings: { permission: "workspace" } });
  const { wire } = await openStart({
    ...support,
    permissions: support.permissions.map((p) => ({ ...p, note: "바뀐 설명" })),
  });
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await waitFor(() => expect(wire.requests("agents.started")).toHaveLength(1));
  await waitFor(() => expect(readStart()?.sent).toBeUndefined());
  expect(startButton()).toBeDisabled();
  expect(wire.starts()).toHaveLength(0);
  expect(wire.requests("projects.trust_preview")).toHaveLength(0);
});

test.each([{ imported: true }, { delegatedBy: "parent" }])(
  "a continuation of %o can only remove targets",
  async (over) => {
    restore();
    useStartDraft.getState().save({ ...readStart()!, kind: "directory", past: { task: "old" } });
    const { wire } = await openStart(support);
    await act(async () => {
      wire.reply("agents.get", { ...chatTask("old", "closed"), profile: "codex", ...over });
      wire.reply("agents.conversation", conversation("old", { tool: "codex" }));
    });
    await screen.findByText("앞의 대화와 같은 도구와 폴더에서 이어집니다.");
    expect(screen.queryByRole("button", { name: /작업 위임 설정/ })).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: "작업 위임 빼기" }));
    await waitFor(() => expect(startButton()).toBeEnabled());
    expect(readStart()?.delegation).toBeUndefined();
  },
);

test.each(["settings", "project"])("a draft retries a repaired %s with the same target", async (why) => {
  const { wire } = await prepared();
  wire.answers["agents.start"] = () => ({
    error: { code: "agents.pair_invalid", detail: { name: "Codex", why, folder: null } },
  });
  await waitFor(() => expect(startButton()).toBeEnabled());
  fireEvent.click(startButton());
  await screen.findByText(why === "settings" ? /도구 설정 파일이 너무 크거나/ : /프로젝트나 기준 브랜치를/);
  expect(readStart()?.delegation?.pairs[0]?.problem).toBe(why);
  expect(startButton()).toBeDisabled();
  await userEvent.click(button(/작업 위임 설정/));
  fireEvent.click(button("다시 확인 Codex"));
  await waitFor(() => expect(button("확인")).toBeEnabled());
  fireEvent.click(button("확인"));
  fireEvent.click(button("저장"));
  await waitFor(() => expect(startButton()).toBeEnabled());
  wire.answers["agents.start"] = () => ({ result: chatTask("next") });
  fireEvent.click(startButton());
  await waitFor(() => expect(useStartDraft.getState().draft).toBeUndefined());
  expect(wire.starts()).toHaveLength(2);
  expect(wire.starts()[1]?.delegation).toEqual(wire.starts()[0]?.delegation);
});
