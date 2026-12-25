import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { RpcProvider } from "../../rpc/RpcProvider";
import { useCurrentProject } from "../projects/store";
import { ProjectWire, projects } from "../projects/test-wire";
import { setEnterSends } from "../settings/preferences";
import { NewTaskDialog } from "./NewTaskDialog";
import { useStartDraft } from "./start/startDraft";
import { profiles } from "./test-fixtures";

beforeEach(() => {
  useStartDraft.getState().clear();
  localStorage.clear();
  useCurrentProject.getState().set("a");
});

async function dialog() {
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
  await waitFor(() => expect(wire.requests("projects.prompts")).toHaveLength(1));
  await act(async () => wire.reply("projects.prompts", { items: [] }));
  return wire;
}

test("with Enter sends on, Enter starts from the instruction and not from the title", async () => {
  setEnterSends(true);
  onTestFinished(() => setEnterSends(false));
  const wire = await dialog();
  const prompt = screen.getByLabelText("지시문");
  expect(prompt).toHaveAccessibleDescription("Enter로 시작, Shift+Enter 줄바꿈");
  await userEvent.type(screen.getByLabelText("제목"), "Fix login{Enter}");
  expect(wire.requests("agents.start")).toHaveLength(0);
  await userEvent.type(prompt, "첫 줄{Shift>}{Enter}{/Shift}둘째 줄");
  expect(wire.requests("agents.start")).toHaveLength(0);
  await userEvent.type(prompt, "{Enter}");
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({ prompt: "첫 줄\n둘째 줄" });
});

test("Ctrl+Enter during a composition starts once with the finished instruction", async () => {
  const wire = await dialog();
  const prompt = screen.getByLabelText("지시문");
  fireEvent.change(prompt, { target: { value: "지시 ㄱ" } });
  fireEvent.compositionStart(prompt);
  fireEvent.keyDown(prompt, { key: "Process", code: "Enter", keyCode: 229, ctrlKey: true, isComposing: true });
  fireEvent.change(prompt, { target: { value: "지시 가" } });
  expect(wire.requests("agents.start")).toHaveLength(0);
  fireEvent.compositionEnd(prompt);
  await waitFor(() => expect(wire.requests("agents.start")).toHaveLength(1));
  expect(wire.request("agents.start").params).toMatchObject({ prompt: "지시 가" });
});
