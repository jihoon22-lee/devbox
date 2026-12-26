import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { emptyForm, openStart, pickTool, startButton } from "./start/start-chat";
import { useStartDraft } from "./start/startDraft";
import { chatReady, chatTask } from "./test-fixtures";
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
  await userEvent.click(button("설정…"));
  fireEvent.click(await screen.findByRole("checkbox", { name: "작업 위임 켜기" }));
  for (let i = 0; i < count; i++) {
    fireEvent.click(button("대상 추가"));
    expect(screen.getByRole("radio", { name: "이 대화의 폴더" })).toBeDisabled();
    await permission("폴더 안에서 쓰기");
    fireEvent.click(button("확인"));
  }
  await userEvent.click(button("저장"));
  await waitFor(() => expect(button("설정…")).toHaveFocus());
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
