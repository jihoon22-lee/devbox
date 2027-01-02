import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { AutomationGrant, AutomationPreview, AutomationRequest, WorkflowRun } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { EditorQuitDialog, prepareEditorQuit } from "../../shell/editorQuit";
import { chatTask } from "../agents/test-fixtures";
import { runFixture } from "../runs/test-wire";
import { AutomationDialog } from "./AutomationDialog";
import { localInput } from "./automation";
import { runId, snapshot, WorkflowWire } from "./fixtures";
import { WorkflowDialog } from "./WorkflowDialog";

const button = (name: string) => screen.getByRole("button", { name });
async function click(name: string) {
  await waitFor(() => expect(button(name)).toBeEnabled());
  await act(async () => {
    fireEvent.click(button(name));
  });
}
const set = (label: string, value: string) => fireEvent.change(screen.getByLabelText(label), { target: { value } });
const future = () => localInput(Date.now() + 3_600_000);
const prompt = "진행 상황을 알려 주세요.";
const preview = "자동 실행 미리 보기";
const approve = "확인하고 자동 실행 허용";
const instruction = "보낼 고정 지시";
const id = "176529cd-908c-44bb-9181-5ae61673cb9a";
const immediate = { type: "atTime" } as const;

function directRun(request: AutomationRequest): WorkflowRun {
  if (request.scope.type !== "task") throw new Error("expected task");
  const { instruction, task } = request.scope;
  const run = snapshot();
  run.id = request.id;
  run.change = 1;
  run.definition = {
    id: request.id,
    name: "한 번만 이어서 지시",
    version: 1,
    steps: [
      { id: "follow", label: "후속 지시", needs: [], action: { type: "followUp", task, instruction, share: [] } },
    ],
  };
  run.bindings = [
    {
      ...run.bindings[0]!,
      step: "follow",
      projectId: "a",
      path: "/fixture/worktree",
      branch: "agent/owned",
      profile: "claude",
      model: "model-A",
      permission: "read-only",
      detail: "확인한 대화",
    },
  ];
  run.steps = [{ ...run.steps[0]!, step: "follow" }];
  return run;
}

function grant(
  request: AutomationRequest = {
    id,
    scope: { type: "task", task: "owned", instruction: prompt, trigger: immediate },
    allowTransfer: false,
    maxCalls: 1,
    notBeforeMs: Date.now() + 60_000,
    expiresMs: Date.now() + 600_000,
  },
): AutomationGrant {
  return {
    request,
    id: request.id,
    runId: request.scope.type === "task" ? request.id : request.scope.run,
    expect: "exact",
    daemonId: "projects",
    acceptedMs: Date.now(),
    updatedMs: Date.now(),
    observation: { key: "seen", point: request.notBeforeMs ?? 0, detail: "정해진 시각" },
    version: 7,
    phase: "armed",
    used: 0,
    reason: null,
    deliveries: [],
  };
}

class Wire extends WorkflowWire {
  changePreview = (_value: AutomationPreview) => {};
  override send(frame: Uint8Array) {
    super.send(frame);
    const { id, method, params } = this.sent.at(-1)!;
    if (typeof method !== "string" || this.hold.has(method)) return;
    let result: unknown;
    if (method === "workflows.automation_preview") {
      const request = params as AutomationRequest;
      const run = request.scope.type === "task" ? directRun(request) : this.run;
      const value: AutomationPreview = {
        request,
        run,
        observation: grant(request).observation,
        expect: "exact",
        nowMs: Date.now(),
      };
      this.changePreview(value);
      result = value;
    } else if (method === "workflows.grant") {
      const { request } = params as { request: AutomationRequest };
      this.grants = [grant(request)];
      this.rev++;
      result = this.grants[0];
    } else if (method === "workflows.revoke") {
      const current = this.grants[0]!;
      const revoked: AutomationGrant = { ...current, version: current.version + 1, phase: "revoked", reason: "user" };
      this.grants = [revoked];
      this.rev++;
      result = revoked;
    } else return;
    queueMicrotask(() => this.deliver({ type: "response", id, result }));
  }
}

function display(wire = new Wire(), props: { task?: string; run?: WorkflowRun } = { task: "owned" }) {
  render(
    <RpcProvider client={wire.client}>
      <AutomationDialog {...props} onClose={vi.fn()} />
    </RpcProvider>,
  );
  return wire;
}
async function prepared(wire = new Wire()) {
  display(wire);
  expect(screen.getByLabelText(instruction)).toHaveValue("");
  set(instruction, prompt);
  expect(button(preview)).toBeDisabled();
  set("이 시각부터", future());
  await click(preview);
  return wire;
}

test("direct consent requires a fresh, exact prompt, target, time, permission and one explicit approval", async () => {
  const wire = await prepared();
  const approval = within(await screen.findByRole("dialog", { name: "자동 실행 허용 확인" }));
  for (const text of [prompt, "/fixture/worktree", "model-A", "read-only"])
    expect(approval.getByText(text)).toBeVisible();
  expect(wire.requests("workflows.grant")).toHaveLength(0);
  const request = wire.request("workflows.automation_preview").params;
  expect(request).toMatchObject({
    scope: { type: "task", task: "owned", instruction: prompt, trigger: immediate },
    allowTransfer: false,
    maxCalls: 1,
  });
  await click(approve);
  expect(wire.request("workflows.grant").params).toEqual({ request, expect: "exact" });
  expect(wire.requests("agents.submit")).toHaveLength(0);
  expect(wire.requests("workflows.start")).toHaveLength(0);
  await click("허용 철회");
  expect(wire.requests("workflows.revoke")).toHaveLength(0);
  await click("자동 실행 철회");
  expect(wire.request("workflows.revoke").params).toEqual({ id: wire.grants[0]!.id, expect: 7 });
  expect(await screen.findByText("철회됨")).toBeVisible();
});

test("a changed workflow revision or connection discards consent without discarding typed text", async () => {
  const wire = await prepared();
  await screen.findByRole("button", { name: approve });
  await act(async () => wire.change());
  await waitFor(() => expect(screen.queryByRole("button", { name: approve })).toBeNull());
  expect(screen.getByLabelText(instruction)).toHaveValue(prompt);
  await click(preview);
  await screen.findByRole("button", { name: approve });
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(button(preview)).toBeEnabled());
  expect(screen.queryByRole("button", { name: approve })).toBeNull();
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test("a lost reply reconciles the same grant without retransmission", async () => {
  const wire = new Wire();
  wire.hold.add("workflows.grant");
  await prepared(wire);
  await click(approve);
  const request = wire.request("workflows.automation_preview").params as AutomationRequest;
  wire.grants = [grant(request)];
  wire.rev++;
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(button("허용 철회")).toBeEnabled());
  expect(wire.requests("workflows.grant")).toHaveLength(1);
  expect(wire.requests("workflows.grants").length).toBeGreaterThan(1);
});

test("a newer armed delivery does not acknowledge a lost revocation, and a fresh one can be reviewed", async () => {
  const wire = new Wire();
  const before = grant();
  wire.grants = [before];
  wire.hold.add("workflows.revoke");
  display(wire);
  await click("허용 철회");
  await click("자동 실행 철회");
  wire.grants = [
    {
      ...before,
      version: before.version + 1,
      used: 1,
      deliveries: [
        {
          step: "follow",
          state: "dispatching",
          atMs: Date.now(),
          modelCall: true,
          requestId: "received",
          cause: "auto",
        },
      ],
    },
  ];
  wire.rev++;
  await act(async () => wire.close());
  await act(async () => wire.connect());
  expect(await screen.findByText(/아직 자동 실행이 허용 중/)).toBeVisible();
  expect(screen.queryByText(/처리 결과를 확인했습니다/)).toBeNull();
  expect(wire.requests("workflows.revoke")).toHaveLength(1);
  wire.hold.delete("workflows.revoke");
  await click("허용 철회");
  expect(wire.requests("workflows.revoke")).toHaveLength(1);
  await click("자동 실행 철회");
  expect(wire.request("workflows.revoke", 1).params).toEqual({ id, expect: before.version + 1 });
  expect(await screen.findByText("철회됨")).toBeVisible();
});

test.each(["missing", "different authorization"])(
  "a %s grant cannot take or resubmit the fixed instruction",
  async (kind) => {
    const wire = new Wire();
    wire.hold.add("workflows.grant");
    await prepared(wire);
    await click(approve);
    const request = wire.request("workflows.automation_preview").params as AutomationRequest;
    if (kind !== "missing") wire.grants = [{ ...grant(request), expect: "a-different-approval" }];
    wire.rev++;
    await act(async () => wire.close());
    await act(async () => wire.connect());
    await waitFor(() => expect(button("다시 확인")).toBeEnabled());
    await click("다시 확인");
    await waitFor(() =>
      expect(wire.requests("workflows.grants").some((r) => (r.params as { runId: string }).runId === request.id)).toBe(
        true,
      ),
    );
    expect(screen.getByText(/처리 여부를 확인하지 못했습니다/)).toBeVisible();
    expect(screen.getByLabelText(instruction)).toHaveValue(prompt);
    expect(button(preview)).toBeDisabled();
    await click("닫기");
    expect(await screen.findByRole("dialog", { name: "자동 실행 설정 닫기" })).toBeVisible();
    await click("계속 편집");
    expect(screen.getByLabelText(instruction)).toHaveValue(prompt);
    expect(wire.requests("workflows.grant")).toHaveLength(1);
  },
);

test("revocation shows the workflow identity and only the originally selected step labels", async () => {
  const wire = new Wire();
  wire.run.definition.steps.push({
    id: "build",
    label: "변경 검사",
    needs: [{ step: "gate", on: "success" }],
    action: { type: "check", projectId: "a", definition: "build", agentStep: null },
  });
  wire.run.bindings.push({ ...wire.run.bindings[0]!, step: "build", projectId: "a" });
  wire.run.steps.push({ ...wire.run.steps[0]!, step: "build", state: "pending" });
  wire.grants = [
    grant({
      ...grant().request,
      scope: { type: "workflow", run: runId, change: 2, steps: ["build"] },
    }),
  ];
  display(wire, { run: wire.run });
  await click("허용 철회");
  const dialog = await screen.findByRole("dialog", { name: "허용 철회 확인" });
  expect(dialog).toHaveTextContent(runId);
  expect(dialog).toHaveTextContent("허용 당시 변경 번호 2");
  expect(dialog).toHaveTextContent("발행 전 확인");
  expect(dialog).toHaveTextContent("변경 검사");
  expect(dialog).toHaveTextContent("build");
  expect(dialog).not.toHaveTextContent("1. 검토");
  expect(wire.requests("workflows.revoke")).toHaveLength(0);
});

test("a different preview or an untyped usage reset can never be accepted", async () => {
  const wire = new Wire();
  wire.changePreview = (value) => {
    if (value.request.scope.type === "task") value.request.scope.instruction = "다른 내용";
  };
  await prepared(wire);
  await screen.findByText(/미리 본 내용이 요청과 다릅니다/);
  wire.changePreview = (value) => {
    value.observation.point = 0;
  };
  set("시작 조건", "usageReset");
  set("이 시각부터", "");
  await click(preview);
  await screen.findByText(/사용량 초기화 시각을 확인할 수 없습니다/);
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test("only a selected effect may transfer a bounded result and the previous review expires when the run changes", async () => {
  const wire = new Wire();
  const run = wire.run;
  run.definition.steps.push({
    id: "agent",
    label: "구현",
    needs: [{ step: "gate", on: "success" }],
    action: {
      type: "agent",
      projectId: "a",
      profile: "claude",
      baseBranch: null,
      instruction: "작은 변경",
      share: ["gate"],
    },
  });
  run.bindings.push({ ...run.bindings[0]!, step: "agent", projectId: "a", profile: "claude" });
  run.steps.push({ ...run.steps[0]!, step: "agent", state: "pending" });
  display(wire, { run });
  const checkbox = await screen.findByRole("checkbox", { name: "2. 구현 자동 실행" });
  expect(checkbox).not.toBeChecked();
  expect(screen.queryByRole("checkbox", { name: "1. 검토 자동 실행" })).toBeNull();
  fireEvent.click(checkbox);
  expect(button(preview)).toBeDisabled();
  fireEvent.click(screen.getByRole("checkbox", { name: "선택한 결과 전달 허용" }));
  set("모델 호출 한도", "2");
  await click(preview);
  expect(wire.request("workflows.automation_preview").params).toMatchObject({
    scope: { type: "workflow", run: runId, change: 3, steps: ["agent"] },
    allowTransfer: true,
    maxCalls: 2,
  });
  await screen.findByRole("button", { name: approve });
  wire.run = { ...run, change: 4 };
  await act(async () => wire.change());
  await waitFor(() => expect(screen.queryByRole("button", { name: approve })).toBeNull());
  expect(button(preview)).toBeDisabled();
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test("synthetic runs expose revocation, never a manual grant or detached clone", async () => {
  const wire = new Wire();
  wire.grants = [grant()];
  wire.run = directRun(wire.grants[0]!.request);
  render(
    <RpcProvider client={wire.client}>
      <WorkflowDialog close={vi.fn()} />
    </RpcProvider>,
  );
  await click("한 번만 이어서 지시 진행 보기");
  await click("자동 실행 관리");
  await click("닫기");
  expect(screen.queryByRole("button", { name: "승인" })).toBeNull();
  expect(screen.queryByRole("button", { name: "이 버전으로 사본 만들기" })).toBeNull();
  expect(wire.requests("workflows.confirm")).toHaveLength(0);
});

test("a refused grant retains the unsent input and cannot reuse the prior approval", async () => {
  const wire = new Wire();
  wire.hold.add("workflows.grant");
  await prepared(wire);
  const approval = await screen.findByRole("button", { name: approve });
  expect(fireEvent.keyDown(approval, { key: "Enter" })).toBe(false);
  expect(wire.requests("workflows.grant")).toHaveLength(0);
  await click(approve);
  await act(async () => {
    wire.deliver({ type: "response", id: wire.request("workflows.grant").id, error: { code: "workflows.changed" } });
  });
  expect(await screen.findByText(/정의, 실행 상태 또는 대상이 달라졌습니다/)).toBeVisible();
  expect(screen.getByLabelText(instruction)).toHaveValue(prompt);
  expect(screen.queryByRole("button", { name: approve })).toBeNull();
  expect(wire.requests("workflows.grant")).toHaveLength(1);
  await click(preview);
  const attempts = wire.requests("workflows.automation_preview").map((f) => (f.params as AutomationRequest).id);
  expect(new Set(attempts).size).toBe(2);
});

test("only live checks with matching project, attempt and evidence can become triggers", async () => {
  const wire = new Wire();
  const check = { ...runFixture, projectId: "a", kind: "task" as const };
  wire.runs = [
    check,
    { ...check, id: "other-project", projectId: "b" },
    { ...check, id: "wrong-kind", kind: "service" },
    { ...check, id: "finished", state: "exited" },
    { ...check, id: "no-attempt", attemptId: null },
  ];
  display(wire);
  set(instruction, prompt);
  set("시작 조건", "fail");
  await waitFor(() => expect((screen.getByLabelText("진행 중인 검사") as HTMLSelectElement).options).toHaveLength(2));
  set("진행 중인 검사", check.id);
  await waitFor(() => expect(wire.request("runtime.evidence").params).toEqual({ runId: check.id }));
  await act(async () =>
    wire.reply("runtime.evidence", { run: { ...check, attemptId: "another" }, before: { head: "a" } }),
  );
  expect(button(preview)).toBeDisabled();
  const count = wire.requests("runtime.evidence").length;
  await click("다시 확인");
  await waitFor(() => expect(wire.requests("runtime.evidence").length).toBeGreaterThan(count));
  await act(async () => wire.reply("runtime.evidence", { run: check, before: { head: "a" } }));
  await click(preview);
  expect(wire.request("workflows.automation_preview").params).toMatchObject({
    scope: { type: "task", trigger: { type: "check", runId: check.id, success: false } },
  });
});

test("prerequisites are other active project conversations and delegation is scoped to the recipient", async () => {
  const wire = new Wire();
  const queued = chatTask("queued-next", "running");
  wire.tasks.push(
    { ...queued, chat: { ...queued.chat!, waiting: 1 } },
    { ...chatTask("elsewhere", "running"), projectId: "b" },
    { ...chatTask("mine", "running"), delegatedBy: "owned" },
  );
  display(wire);
  set(instruction, prompt);
  const ids = (name: string) =>
    Array.from((screen.getByLabelText(name) as HTMLSelectElement).options, (o) => o.value).filter(Boolean);
  set("시작 조건", "prerequisite");
  await waitFor(() => expect(ids("기다릴 대화")).toEqual(["other"]));
  set("시작 조건", "delegation");
  expect(ids("맡긴 작업")).toEqual(["mine"]);
  set("맡긴 작업", "mine");
  await click(preview);
  expect(wire.request("workflows.automation_preview").params).toMatchObject({
    scope: { type: "task", trigger: { type: "delegation", child: "mine" } },
  });
});

test("held history is read-only and older pages and global filters use the exact cursor", async () => {
  const wire = new Wire();
  wire.grants = [{ ...grant(), phase: "held", reason: "restarted" }];
  wire.grantsNext = id;
  display(wire);
  expect(await screen.findByText("데몬이 다시 시작됐습니다.")).toBeVisible();
  expect(screen.queryByRole("button", { name: "허용 철회" })).toBeNull();
  await click("이전 허용 더 보기");
  await waitFor(() =>
    expect(wire.request("workflows.grants", -1).params).toEqual({ task: "owned", runId: null, before: id }),
  );
  await click("전체 내역 보기");
  await waitFor(() =>
    expect(wire.request("workflows.grants", -1).params).toEqual({ task: null, runId: null, before: null }),
  );
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test("an edited workflow call limit alone needs confirmation on Escape", async () => {
  const wire = new Wire();
  wire.run.definition.steps[0]!.action = { type: "check", projectId: "a", definition: "check", agentStep: null };
  display(wire, { run: wire.run });
  const limit = await screen.findByLabelText("모델 호출 한도");
  fireEvent.change(limit, { target: { value: "2" } });
  fireEvent.keyDown(document, { key: "Escape" });
  await click("계속 편집");
  expect(limit).toHaveValue("2");
  expect(wire.requests("workflows.grant")).toHaveLength(0);
});

test("native close cannot approve or discard a pending grant and keeps a refused instruction", async () => {
  const wire = new Wire();
  wire.hold.add("workflows.grant");
  render(<EditorQuitDialog />);
  await prepared(wire);
  await click(approve);
  const attempt = new AbortController();
  const blocked = vi.fn();
  await expect(prepareEditorQuit(attempt.signal, blocked)).resolves.toBe(false);
  expect(blocked).toHaveBeenCalledOnce();
  expect(screen.queryByRole("button", { name: "입력 버리고 종료" })).toBeNull();
  attempt.abort();
  await act(async () => {
    wire.deliver({ type: "response", id: wire.request("workflows.grant").id, error: { code: "workflows.changed" } });
  });
  await screen.findByText(/정의, 실행 상태 또는 대상이 달라졌습니다/);
  const retry = new AbortController();
  act(() => {
    void prepareEditorQuit(retry.signal, blocked);
  });
  expect(button("입력 버리고 종료")).toBeEnabled();
  act(() => retry.abort());
  expect(screen.getByLabelText(instruction)).toHaveValue(prompt);
  expect(wire.requests("workflows.grant")).toHaveLength(1);
});
