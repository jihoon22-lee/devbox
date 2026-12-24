import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { NewTaskDialog } from "./NewTaskDialog";
import { useStartDraft } from "./start/startDraft";
import { profiles } from "./test-fixtures";
import { type AgentDraft, useAgentsUi } from "./ui";

beforeEach(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
  useStartDraft.getState().clear();
  localStorage.clear();
  useCurrentProject.getState().set("a");
});
afterEach(() => useAgentsUi.getState().setCreating(false));

/** Opens the form the way the app does: the draft is in place before the form mounts, the lists arrive after. */
async function open(draft: AgentDraft) {
  useAgentsUi.getState().setCreating(true, draft);
  const wire = new ProjectWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <NewTaskDialog open onOpenChange={vi.fn()} onCreated={vi.fn()} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items: projects });
    wire.reply("agents.profiles", { items: profiles });
  });
  return wire;
}
// The select shows its value's name a tick after its options arrive.
const project = () => screen.getByRole("combobox", { name: "프로젝트" });
const CHOOSE = "에이전트 작업을 만들 프로젝트를 선택해 주세요.";

test("a draft's title, project, base branch and place fill the form, and only [시작] starts it", async () => {
  const wire = await open({
    prompt: "원래 지시",
    title: "Same again",
    kind: "worktree",
    projectId: "b",
    baseBranch: "develop",
  });
  expect(screen.getByLabelText("제목")).toHaveValue("Same again");
  await waitFor(() => expect(project()).toHaveTextContent("family"));
  expect(screen.getByLabelText("기준 브랜치")).toHaveValue("develop");
  expect(screen.getByRole("radio", { name: "작업 폴더" })).toBeChecked();
  expect(screen.getByLabelText("지시문")).toHaveValue("원래 지시");
  await waitFor(() => expect(wire.requests("projects.prompts")).toHaveLength(1));
  expect(wire.request("projects.prompts").params).toEqual({ id: "b" });
  await act(async () => wire.reply("projects.prompts", { items: [] }));
  expect(wire.requests("agents.start")).toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toEqual({
    requestId: expect.any(String),
    target: { kind: "worktree", projectId: "b", baseBranch: "develop", branch: null },
    title: "Same again",
    profile: "claude",
    prompt: "원래 지시",
    mode: "cli",
  });
});

test("a missing draft project requires a deliberate replacement before starting", async () => {
  const wire = await open({ title: "Fallback", prompt: "원래 지시", projectId: "gone" });
  expect(await screen.findByText(/초안의 프로젝트가 목록에 없습니다/)).toBeVisible();
  expect(screen.getByRole("button", { name: "시작" })).toBeDisabled();
  expect(wire.requests("projects.prompts")).toHaveLength(0);
  act(() => project().focus());
  await userEvent.keyboard("{Enter}");
  await screen.findByRole("listbox");
  await userEvent.keyboard("{End}{Enter}");
  await waitFor(() => expect(wire.requests("projects.prompts")).toHaveLength(1));
  expect(wire.request("projects.prompts").params).toEqual({ id: "b" });
  await act(async () => wire.reply("projects.prompts", { items: [] }));
  await userEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({ target: { projectId: "b" }, prompt: "원래 지시" });
});

test.each([
  ["Fix " + "😀".repeat(117), /120자/],
  ["Fix\x07this", /제어 문자/],
  ["Fix\x91this", /제어 문자/],
] as const)("an invalid draft title explains the disabled start and can be replaced: %s", async (title, message) => {
  await open({ prompt: "원래 지시", title });
  const input = screen.getByLabelText("제목");
  expect(input).toBeInvalid();
  expect(input).toHaveAccessibleDescription(message);
  expect(screen.getByRole("button", { name: "시작" })).toBeDisabled();
  await userEvent.clear(input);
  await userEvent.type(input, "Fixed");
  expect(input).toBeValid();
  expect(screen.getByRole("button", { name: "시작" })).toBeEnabled();
});

test("retyping the suggested name is explicit and clearing it explains automatic naming", async () => {
  const wire = await open({ prompt: "원래 지시", title: "Fix Login" });
  const branch = screen.getByLabelText("브랜치 이름");
  await userEvent.clear(branch);
  expect(branch).toHaveAccessibleDescription(/비우면 제목에서/);
  await userEvent.type(branch, "fix-login");
  await userEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({ target: { branch: "fix-login" } });
});

test("when a branch occupies the entire agent prefix, renaming the suffix is not suggested", async () => {
  const wire = await open({ prompt: "원래 지시", title: "Fix Login" });
  await userEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  await act(async () => {
    wire.deliver({
      type: "response",
      id: wire.request("agents.start").id,
      error: { code: "agents.branch_exists", detail: { branch: "agent" } },
    });
  });
  expect(await screen.findByRole("alert")).toHaveTextContent(/agent.*브랜치.*agent\//);
});

test("a draft's project removed while the form is open blocks the start instead of moving to another project", async () => {
  const wire = await open({ prompt: "원래 지시", projectId: "b" });
  await waitFor(() => expect(project()).toHaveTextContent("family"));
  await userEvent.type(screen.getByLabelText("제목"), "Removed meanwhile");
  const sub = wire.sent.find((message) => message.topic === "projects.changed")!;
  await act(async () => wire.deliver({ type: "event", subId: sub.id, rev: "2", payload: { rev: "2" } }));
  await waitFor(() => expect(wire.requests("projects.list")).toHaveLength(2));
  // Only the current project is left; the form must not quietly switch to it.
  await act(async () => wire.reply("projects.list", { rev: "2", items: [projects[0]] }));
  expect(await screen.findByText(CHOOSE)).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "시작" })).toBeDisabled();
  expect(wire.requests("agents.start")).toHaveLength(0);
});
