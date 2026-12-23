import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { NewTaskDialog } from "./NewTaskDialog";
import { useStartDraft } from "./start/startDraft";
import { profiles } from "./test-fixtures";

beforeEach(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
  useStartDraft.getState().clear();
  localStorage.clear();
});

const antigravity = {
  id: "antigravity",
  label: "Antigravity",
  command: "agy",
  hooks: "antigravity" as const,
  waitingPatterns: [],
  promptArg: null,
};

/** The dialog with the Antigravity profile last used for the project, or Claude Code. */
async function dialog(saved: "antigravity" | "claude") {
  localStorage.setItem("devbox.newTask.lastProfile.a", saved);
  useCurrentProject.getState().set("a");
  const wire = new ProjectWire({ trustNotRequired: true });
  render(
    <RpcProvider client={wire.client}>
      <NewTaskDialog open onOpenChange={vi.fn()} onCreated={vi.fn()} />
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.profiles")).toHaveLength(1));
  await act(async () => {
    wire.reply("projects.list", { rev: "1", items: projects });
    wire.reply("agents.profiles", { items: [...profiles, antigravity] });
  });
  await waitFor(() => expect(wire.requests("projects.prompts")).toHaveLength(1));
  await act(async () => wire.reply("projects.prompts", { items: [] }));
  return wire;
}

/** Opens the tool list with the keyboard, as the dialog's other tests do. */
async function openTools() {
  act(() => screen.getByRole("combobox", { name: "도구" }).focus());
  await userEvent.keyboard("{Enter}");
  await screen.findByRole("listbox");
}

test("the Antigravity tool is offered by its label like the others", async () => {
  await dialog("claude");
  await openTools();
  const offered = (await screen.findAllByRole("option")).map((option) => option.textContent);
  expect(offered).toEqual(["Claude Code", "Codex", "Antigravity"]);
});

const BLOCKED = "Antigravity는 아직 작업 폴더에서만 시작할 수 있습니다.";

test("an Antigravity task in a work folder sends its prompt like any other", async () => {
  const wire = await dialog("antigravity");
  await waitFor(() => expect(screen.getByRole("combobox", { name: "도구" })).toHaveTextContent("Antigravity"));
  expect(screen.queryByText(BLOCKED)).not.toBeInTheDocument();
  await userEvent.type(screen.getByLabelText("지시문"), "fix it");
  await userEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({
    profile: "antigravity",
    target: { kind: "worktree", projectId: "a" },
    prompt: "fix it",
  });
});

test("another place blocks Antigravity with the reason and stays the user's choice", async () => {
  const wire = await dialog("claude");
  const own = screen.getByRole("radio", { name: "프로젝트" });
  await userEvent.click(own);
  expect(screen.queryByText(BLOCKED)).not.toBeInTheDocument();
  await openTools();
  await userEvent.keyboard("{End}{Enter}");
  expect(screen.getByText(BLOCKED)).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "시작" })).toBeDisabled();
  expect(own).toBeChecked();
  await openTools();
  await userEvent.keyboard("{Home}{Enter}");
  expect(screen.queryByText(BLOCKED)).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole("button", { name: "시작" }));
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({
    profile: "claude",
    target: { kind: "project", projectId: "a" },
  });
});
