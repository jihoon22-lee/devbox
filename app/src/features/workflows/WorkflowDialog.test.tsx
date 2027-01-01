import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { RpcProvider } from "../../rpc/RpcProvider";
import { plainInstruction, referenceBlock } from "../agents/context/model";
import { sendToNote, useSendToNote } from "../notes/sendToNote";
import { currentId, runId, WorkflowWire } from "./fixtures";
import { WorkflowDialog } from "./WorkflowDialog";
import { openWorkflows, WorkflowHost } from "./WorkflowHost";

const button = (name: string) => screen.getByRole("button", { name });
const text = (name: string) => screen.getByRole("textbox", { name });
const click = async (name: string) => {
  await waitFor(() => expect(button(name)).toBeEnabled());
  await act(async () => {
    fireEvent.click(button(name));
  });
};
const edit = (name: string, value: string) => fireEvent.change(text(name), { target: { value } });

function display(wire = new WorkflowWire(), definition?: string) {
  render(
    <RpcProvider client={wire.client}>
      <WorkflowDialog close={vi.fn()} definition={definition} />
    </RpcProvider>,
  );
  return wire;
}

test("a saved graph needs its own preview and a single explicit start, even if the receipt is lost", async () => {
  const wire = display();
  await click("발행 전 확인 편집");
  expect(wire.request("workflows.list").params).toEqual({ task: null, before: null });
  await click("실행 미리 보기");
  expect(await screen.findByText("명시적 확인이 필요합니다.")).toBeVisible();
  expect(wire.requests("workflows.start")).toHaveLength(0);
  await click("확인하고 시작");
  const start = wire.request("workflows.start");
  expect(start.params).toEqual({ id: currentId, requestId: expect.any(String), expect: "sealed" });
  const { requestId } = start.params as { requestId: string };
  wire.run.id = requestId;
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(wire.request("workflows.run").params).toEqual({ id: requestId }));
  await waitFor(() => expect(button("승인")).toBeEnabled());
  expect(wire.requests("workflows.start")).toHaveLength(1);
  expect(wire.requests("workflows.confirm")).toHaveLength(0);
});

test("an archived version is an editable copy and save neither edits the original nor starts it", async () => {
  const wire = display(new WorkflowWire(), currentId + "#1");
  expect(await screen.findByRole("textbox", { name: "워크플로 이름" })).toHaveValue("초기 검토");
  expect(wire.request("workflows.revision").params).toEqual({ id: currentId, version: 1 });
  edit("워크플로 이름", "별도 검토");
  await click("저장 내용 확인");
  await click("확인하고 저장");
  await waitFor(() => expect(wire.request("workflows.save").params).toMatchObject({ name: "별도 검토", version: 0 }));
  expect(wire.definition.id).not.toBe(currentId);
  await waitFor(() => expect(button("실행 미리 보기")).toBeEnabled());
  expect(wire.requests("workflows.start")).toHaveLength(0);
});

test("opening a versioned link in the actual host only prepares a new draft", async () => {
  const wire = new WorkflowWire();
  render(
    <RpcProvider client={wire.client}>
      <WorkflowHost />
    </RpcProvider>,
  );
  await act(async () => openWorkflows(currentId + "#1"));
  expect(await screen.findByRole("textbox", { name: "워크플로 이름" })).toHaveValue("초기 검토");
  expect(wire.request("workflows.revision").params).toEqual({ id: currentId, version: 1 });
  expect(screen.getByText(/원본의 실행과 승인은 이어지지 않습니다/)).toBeVisible();
  expect(button("실행 미리 보기")).toBeDisabled();
  expect(wire.requests("workflows.definition")).toHaveLength(0);
  expect(wire.requests("workflows.preview")).toHaveLength(0);
  expect(wire.requests("workflows.save")).toHaveLength(0);
  expect(wire.requests("workflows.start")).toHaveLength(0);
  await click("닫기");
  await click("입력 버리기");
});

test("concurrent edits preserve the draft, block overwrite and allow an explicit fork", async () => {
  const wire = display(new WorkflowWire(), currentId);
  await screen.findByRole("textbox", { name: "워크플로 이름" });
  edit("워크플로 이름", "로컬 편집");
  expect(button("실행 미리 보기")).toBeDisabled();
  wire.definition = { ...wire.definition, version: 3 };
  await act(async () => wire.change());
  await click("사본으로 편집");
  expect(text("워크플로 이름")).toHaveValue("로컬 편집");
  await click("저장 내용 확인");
  await click("확인하고 저장");
  await waitFor(() => expect(wire.request("workflows.save").params).toMatchObject({ name: "로컬 편집", version: 0 }));
  expect(wire.definition.id).not.toBe(currentId);
});

test("a newer list preserves the comparison while a delayed detail cannot reuse an approval", async () => {
  const wire = new WorkflowWire();
  for (const id of ["first", "second"]) {
    wire.run.definition.steps.push({ ...wire.run.definition.steps[0]!, id, label: id });
    wire.run.steps.push({ ...wire.run.steps[0]!, step: id, task: id, state: "success" });
    wire.run.bindings.push({ ...wire.run.bindings[0]!, step: id });
  }
  display(wire);
  await click("발행 전 확인 진행 보기");
  const selection = await screen.findByRole("checkbox", { name: /first/ });
  fireEvent.click(selection);
  await click("승인");
  wire.hold.add("workflows.run");
  wire.run.change++;
  await act(async () => wire.change());
  expect(await screen.findByText(/실행 상태가 바뀌었거나/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "이 단계 승인" })).toBeNull();
  expect(button("승인")).toBeDisabled();
  expect(selection).toBeInTheDocument();
  expect(selection).toBeChecked();
  await act(async () => wire.deliver({ type: "response", id: wire.request("workflows.run", -1).id, result: wire.run }));
  await waitFor(() => expect(button("승인")).toBeEnabled());
  expect(screen.queryByRole("button", { name: "이 단계 승인" })).toBeNull();
  expect(selection).toBeChecked();
});

test("a refresh of the same execution disables a review in place until its number is verified", async () => {
  const wire = display();
  await click("발행 전 확인 진행 보기");
  await click("승인");
  const approval = button("이 단계 승인");
  wire.hold.add("workflows.run");
  await act(async () => wire.change());
  await waitFor(() => expect(approval).toBeDisabled());
  expect(approval).toBeInTheDocument();
  await act(async () => wire.deliver({ type: "response", id: wire.request("workflows.run", -1).id, result: wire.run }));
  await waitFor(() => expect(approval).toBeEnabled());
  expect(screen.getByRole("button", { name: "이 단계 승인" })).toBe(approval);
  expect(wire.requests("workflows.confirm")).toHaveLength(0);
});

test("stale approval cannot send a decision after the run changes", async () => {
  const wire = display();
  await click("발행 전 확인 진행 보기");
  await click("승인");
  expect(button("이 단계 승인")).toBeEnabled();
  wire.run.change++;
  await act(async () => wire.change());
  await waitFor(() => expect(screen.queryByRole("button", { name: "이 단계 승인" })).toBeNull());
  expect(wire.requests("workflows.confirm")).toHaveLength(0);
  await click("거절");
  await click("이 단계 거절");
  expect(wire.request("workflows.confirm").params).toEqual({ id: runId, expect: 4, step: "gate", approve: false });
});

test.each([
  ["멈추기", "워크플로 멈추기", "pause"],
  ["계속", "워크플로 계속", "resume"],
  ["실행 취소", "이번 실행 취소", "cancel"],
])("%s only submits a reviewed run change", async (control, confirm, method) => {
  const wire = new WorkflowWire();
  if (method === "resume") wire.run.state = "paused";
  display(wire);
  await click("발행 전 확인 진행 보기");
  await click(control);
  expect(wire.requests("workflows." + method)).toHaveLength(0);
  await click(confirm);
  expect(wire.request("workflows." + method).params).toEqual({ id: runId, expect: 3 });
});

test("changing pages reads only the chosen cursor, with an explicit way back", async () => {
  const wire = new WorkflowWire();
  wire.next = runId;
  display(wire);
  await click("이전 실행 더 보기");
  await waitFor(() => expect(wire.request("workflows.list", -1).params).toEqual({ task: null, before: runId }));
  await click("최근 실행 보기");
  await waitFor(() => expect(wire.request("workflows.list", -1).params).toEqual({ task: null, before: null }));
});

const pick = (name: string, value: string) =>
  fireEvent.change(screen.getByRole("combobox", { name }), { target: { value } });

async function add(kind: string) {
  pick("추가할 단계 종류", kind);
  await click("단계 추가");
}

test("multiple prerequisites, outcome selection and explicit result sharing survive the save", async () => {
  const wire = display(new WorkflowWire(), currentId);
  await screen.findByRole("textbox", { name: "워크플로 이름" });
  await add("confirm");
  edit("단계 이름", "진행");
  edit("확인 질문", "진행할까요?");
  pick("1. 검토 조건", "settled");
  await add("record");
  pick("앞 단계 추가", "gate");
  pick("1. 검토 조건", "unknown");
  fireEvent.click(screen.getByRole("checkbox", { name: "1. 검토" }));
  await click("저장 내용 확인");
  await click("확인하고 저장");
  await waitFor(() => expect(wire.definition.version).toBe(3));
  expect(wire.definition.steps.at(-1)).toMatchObject({
    needs: [
      { step: "s1", on: "success" },
      { step: "gate", on: "unknown" },
    ],
    action: { type: "record", share: ["gate"] },
  });
  expect(wire.requests("workflows.start")).toHaveLength(0);
});

test("eligible chats can be observed while only owned idle chats accept a fixed follow-up", async () => {
  const wire = display(new WorkflowWire(), currentId);
  await screen.findByRole("textbox", { name: "워크플로 이름" });
  await add("wait");
  const ids = (name: string) =>
    Array.from((screen.getByRole("combobox", { name }) as HTMLSelectElement).options, (o) => o.value).filter(Boolean);
  await waitFor(() => expect(ids("기다릴 에이전트 작업")).toEqual(["owned", "other", "stopped"]));
  pick("기다릴 에이전트 작업", "other");
  await add("followUp");
  await waitFor(() => expect(ids("이어서 지시할 대화")).toEqual(["owned"]));
  pick("이어서 지시할 대화", "owned");
  edit("고정 지시", "결과를 정리하세요.");
  await click("저장 내용 확인");
  await click("확인하고 저장");
  await waitFor(() => expect(wire.definition.version).toBe(3));
  expect(wire.definition.steps.at(-1)?.action).toEqual({
    type: "followUp",
    task: "owned",
    instruction: "결과를 정리하세요.",
    share: [],
  });
  expect(wire.requests("agents.send")).toHaveLength(0);
});

test("an incomplete preview never starts a run", async () => {
  const wire = new WorkflowWire();
  wire.run.bindings = [];
  display(wire, currentId);
  await click("실행 미리 보기");
  expect(await screen.findByText(/실행 상태 또는 대상이 달라졌습니다/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "확인하고 시작" })).toBeNull();
  expect(wire.requests("workflows.start")).toHaveLength(0);
});

test("disconnect revokes the reviewed target, never revives its old start button and keeps the graph", async () => {
  const wire = display(new WorkflowWire(), currentId);
  await click("실행 미리 보기");
  await screen.findByRole("button", { name: "확인하고 시작" });
  await act(async () => wire.close());
  await act(async () => wire.connect());
  await waitFor(() => expect(button("실행 미리 보기")).toBeEnabled());
  expect(screen.queryByRole("button", { name: "확인하고 시작" })).toBeNull();
  expect(text("워크플로 이름")).toHaveValue("발행 전 확인");
  expect(wire.requests("workflows.start")).toHaveLength(0);
});

test("a received record is copied on request only, with no write to notes", async () => {
  const wire = new WorkflowWire();
  wire.run.state = "completed";
  wire.run.steps[0]!.state = "success";
  const draft = "개발 기록\n\n- 검토 · 성공";
  wire.run.steps[0]!.draft = draft;
  const writeText = vi.fn().mockResolvedValue(undefined);
  const old = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
  try {
    display(wire);
    await click("발행 전 확인 진행 보기");
    await screen.findByText(/개발 기록/);
    expect(writeText).not.toHaveBeenCalled();
    await click("노트 초안 복사");
    expect(await screen.findByText("노트 초안을 복사했습니다.")).toBeVisible();
    expect(writeText).toHaveBeenCalledWith(draft);
    sendToNote({ text: "기존 노트 초안", sources: Promise.resolve([]) });
    await click("노트로 보내기");
    expect(useSendToNote.getState().parcel?.text).toBe("기존 노트 초안");
    useSendToNote.setState({ parcel: undefined });
    await click("노트로 보내기");
    expect(useSendToNote.getState().parcel?.text).toBe(draft);
    expect(wire.sent.some((f) => String(f.method).startsWith("notes."))).toBe(false);
  } finally {
    useSendToNote.setState({ parcel: undefined });
    if (old) Object.defineProperty(navigator, "clipboard", old);
    else Reflect.deleteProperty(navigator, "clipboard");
  }
});

test("one reviewed instruction contains only the chosen outcomes and grants a single step", async () => {
  const wire = new WorkflowWire();
  const { definition, bindings, steps } = wire.run;
  steps[0] = { ...steps[0]!, state: "success", task: "first", runId: "check-one", detail: "private result" };
  definition.steps.push({
    id: "next",
    label: "다음 작업",
    needs: [{ step: "gate", on: "success" }],
    action: { type: "followUp", task: "destination", instruction: "검토하세요.", share: ["gate"] },
  });
  bindings.push({
    ...bindings[0]!,
    step: "next",
    profile: "tool",
    model: "model-A",
    permission: "review-only",
    path: "/fixture/devbox",
  });
  steps.push({ ...steps[0]!, step: "next", state: "awaiting", detail: null, task: null, runId: null });
  display(wire);
  await click("발행 전 확인 진행 보기");
  await click("승인");
  const decision = within(await screen.findByRole("dialog", { name: "이 단계 승인" }));
  expect(decision.getByText("model-A")).toBeVisible();
  expect(decision.getByText("review-only")).toBeVisible();
  const instruction = decision.getByText(/선택한 선행 결과/);
  expect(instruction.textContent).toBe(
    "검토하세요.\n\n" + referenceBlock(["선택한 선행 결과\n- 검토 · 성공 · 작업 ID first · 실행 ID check-one"]),
  );
  expect(plainInstruction(instruction.textContent!)).toBe("검토하세요.");
  expect(wire.requests("workflows.confirm")).toHaveLength(0);
  await click("이 단계 승인");
  expect(wire.request("workflows.confirm").params).toEqual({ id: runId, expect: 3, step: "next", approve: true });
  expect(wire.requests("workflows.confirm")).toHaveLength(1);
});

test("an unconfirmed receipt shows its reason and cannot resume or replay", async () => {
  const wire = new WorkflowWire();
  wire.run.state = "unconfirmed";
  wire.run.steps[0]!.state = "unconfirmed";
  wire.run.steps[0]!.detail = "접수를 확인하지 못했습니다.";
  display(wire);
  await click("발행 전 확인 진행 보기");
  expect(await screen.findByText("접수를 확인하지 못했습니다.")).toBeVisible();
  expect(screen.queryByRole("button", { name: "계속" })).toBeNull();
  expect(screen.queryByRole("button", { name: "승인" })).toBeNull();
  expect(wire.requests("workflows.confirm")).toHaveLength(0);
  expect(wire.requests("workflows.start")).toHaveLength(0);
});
