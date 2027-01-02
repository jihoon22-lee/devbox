import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { AgentDataProvider } from "../features/agents/AgentData";
import { AgentPane } from "../features/agents/AgentPane";
import { ProjectDataProvider } from "../features/projects/ProjectData";
import { localInput } from "../features/workflows/automation";
import { currentId, WorkflowWire } from "../features/workflows/fixtures";
import { WorkflowDialog } from "../features/workflows/WorkflowDialog";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider } from "../ui";
import { PaneContext } from "../workbench/pane";
import { EditorQuitDialog, editorsReady, prepareEditorQuit } from "./editorQuit";
import { createQuitPreparation } from "./quitPreparation";

class RestartWire extends WorkflowWire {
  daemon = "projects";
  override deliver(message: unknown) {
    if (message && typeof message === "object" && "type" in message && message.type === "welcome")
      super.deliver({ ...message, daemonId: this.daemon });
    else super.deliver(message);
  }

  async restart(hold: string) {
    this.hold.add(hold);
    const before = this.requests(hold).length;
    this.daemon = "restarted";
    await act(async () => this.close());
    await act(async () => this.connect());
    await waitFor(() => expect(this.requests(hold).length).toBeGreaterThan(before));
    expect(this.client.daemonId).toBe(this.daemon);
  }
}

const button = (name: string) => screen.getByRole("button", { name });
const discard = "입력 버리고 종료";
const cancel = "취소";

function requestQuit() {
  const owner = new AbortController();
  let decision: Promise<boolean> | undefined;
  act(() => {
    decision = prepareEditorQuit(owner.signal, vi.fn());
  });
  expect(button(discard)).toBeEnabled();
  return { decision, rollback: () => act(() => owner.abort()) };
}

test("a workflow step selection survives quit cancellation across a daemon reset of the progress page", async () => {
  const wire = new RestartWire();
  wire.run.definition.steps[0]!.action = { type: "check", projectId: "a", definition: "check", agentStep: null };
  render(
    <RpcProvider client={wire.client}>
      <EditorQuitDialog />
      <WorkflowDialog close={vi.fn()} />
    </RpcProvider>,
  );
  const progress = await screen.findByRole("button", { name: "발행 전 확인 진행 보기" });
  await waitFor(() => expect(progress).toBeEnabled());
  fireEvent.click(progress);
  fireEvent.click(await screen.findByRole("button", { name: "자동 실행 관리" }));
  const name = "1. 검토 자동 실행";
  fireEvent.click(await screen.findByLabelText(name));
  await waitFor(() => expect(button("자동 실행 미리 보기")).toBeEnabled());
  const review = requestQuit();
  await wire.restart("workflows.run");
  fireEvent.click(button(cancel));
  await expect(review.decision).resolves.toBe(false);
  review.rollback();
  expect(screen.getByLabelText(name)).toBeChecked();
  expect(button("자동 실행 미리 보기")).toBeDisabled();
  wire.hold.delete("workflows.run");
  await act(async () => wire.reply("workflows.run", wire.run));
  await waitFor(() => expect(button("자동 실행 미리 보기")).toBeEnabled());
  expect(screen.getByLabelText(name)).toBeChecked();
  requestQuit().rollback();
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test("an agent's unsent automatic instruction survives a daemon reset while its detail is being fetched", async () => {
  const wire = new RestartWire();
  render(
    <RpcProvider client={wire.client}>
      <EditorQuitDialog />
      <TooltipProvider>
        <AgentDataProvider>
          <ProjectDataProvider>
            <PaneContext.Provider value={{ active: true, holdsFocus: () => true }}>
              <AgentPane id="owned" />
            </PaneContext.Provider>
          </ProjectDataProvider>
        </AgentDataProvider>
      </TooltipProvider>
    </RpcProvider>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "자동 실행" }, { timeout: 5000 }));
  const name = "보낼 고정 지시";
  fireEvent.change(await screen.findByLabelText(name), { target: { value: "사용자 입력" } });
  const time = localInput(Date.now() + 3_600_000);
  fireEvent.change(screen.getByLabelText("이 시각부터"), { target: { value: time } });
  await waitFor(() => expect(button("자동 실행 미리 보기")).toBeEnabled());
  const review = requestQuit();
  await wire.restart("agents.list");
  fireEvent.click(button(cancel));
  await expect(review.decision).resolves.toBe(false);
  review.rollback();
  expect(screen.getByLabelText(name)).toHaveValue("사용자 입력");
  expect(screen.getByLabelText("이 시각부터")).toHaveValue(time);
  expect(button("자동 실행 미리 보기")).toBeDisabled();
  wire.hold.delete("agents.list");
  await act(async () => wire.reply("agents.list", { rev: "2", items: wire.tasks, inbox: [] }));
  await waitFor(() => expect(button("자동 실행 미리 보기")).toBeEnabled());
  expect(screen.getByLabelText(name)).toHaveValue("사용자 입력");
  expect(screen.getByLabelText("이 시각부터")).toHaveValue(time);
  requestQuit().rollback();
  expect(wire.requests("workflows.automation_preview")).toHaveLength(0);
  expect(wire.requests("workflows.grant")).toHaveLength(0);
  expect(wire.requests("agents.submit")).toHaveLength(0);
});

test("a background refresh without an edit does not invalidate consent", async () => {
  const wire = new WorkflowWire();
  render(
    <RpcProvider client={wire.client}>
      <EditorQuitDialog />
      <WorkflowDialog close={vi.fn()} definition={currentId} />
    </RpcProvider>,
  );
  const input = await screen.findByLabelText("워크플로 이름");
  fireEvent.change(input, { target: { value: "같은 초안" } });
  const review = requestQuit();
  try {
    const count = wire.requests("workflows.list").length;
    await act(async () => wire.change());
    await waitFor(() => expect(wire.requests("workflows.list").length).toBeGreaterThan(count));
    fireEvent.click(button(discard));
    await expect(review.decision).resolves.toBe(true);
    expect(editorsReady()).toBe(true);
  } finally {
    review.rollback();
  }
  expect(input).toHaveValue("같은 초안");
});

test("a new draft arriving during document preparation invalidates the final native acknowledgement", async () => {
  let finish!: (safe: boolean) => void;
  const documents = {
    prepareWindowClose: () =>
      new Promise<boolean>((resolve) => {
        finish = resolve;
      }),
    cancelWindowClose: vi.fn(),
  };
  const ack = vi.fn(async () => {});
  const stage = createQuitPreparation(
    documents,
    ack,
    vi.fn(),
    (signal) => prepareEditorQuit(signal, vi.fn()),
    editorsReady,
  );
  const wire = new WorkflowWire();
  const result = stage.prepare(1);
  try {
    // An archived workflow is copied into a fresh draft after its read completes.
    render(
      <RpcProvider client={wire.client}>
        <WorkflowDialog close={vi.fn()} definition={currentId + "#1"} />
      </RpcProvider>,
    );
    expect(await screen.findByLabelText("워크플로 이름")).toHaveValue("초기 검토");
    await act(async () => {
      finish(true);
      await result;
    });
    expect(ack).toHaveBeenCalledWith(1, false);
    expect(documents.cancelWindowClose).toHaveBeenCalledOnce();
  } finally {
    act(() => stage.cancel(1));
  }
});
