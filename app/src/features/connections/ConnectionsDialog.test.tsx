import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type {
  AgentConnection,
  ConnectionIntent,
  ExternalProtocol,
  ExternalTask,
  SaveConnection,
} from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
import { EditorQuitDialog, prepareEditorQuit } from "../../shell/editorQuit";
import { ProjectWire } from "../projects/test-wire";
import { ConnectionsDialog } from "./ConnectionsDialog";

const id = "external";
function link(protocol: ExternalProtocol = "a2a", write = true): AgentConnection {
  return {
    id,
    version: 1,
    archived: false,
    checkedMs: 10,
    config: {
      name: "연결1",
      protocol,
      endpoint: "https://example.invalid/v1",
      cardUrl: null,
      secretRef: "TEST",
      write,
    },
    info: {
      name: "Server",
      description: "sample",
      skills: ["session-status"],
      binding: protocol === "a2a" ? "jsonRpc" : "sse",
      canSend: write,
      canCancel: protocol === "a2a" && write,
      streaming: true,
    },
  };
}
function task(key: string): ExternalTask {
  return {
    header: {
      id: key,
      connection: id,
      origin: null,
      version: 1,
      previous: null,
      operation: "send",
      delivery: "observed",
      state: "inputRequired",
      remoteId: "r1",
      startedMs: 1,
      updatedMs: 2,
      update: 2,
      fault: null,
    },
    snapshot: {
      statusId: null,
      remoteId: "r1",
      threadId: null,
      runId: null,
      contextId: "c1",
      state: "inputRequired",
      events: [{ kind: "answer", id: null, name: null, text: "what next?" }],
      artifacts: [],
      interrupts: [],
    },
  };
}
class Wire extends ProjectWire {
  constructor(public c: AgentConnection) {
    super();
  }
  entry: ExternalTask | null = null;
  hold = false;
  previewDelay = false;
  unavailable?: "error" | "missing";
  locked = false;
  rev = 1;
  change() {
    const subs = this.sent.filter((event) => event.topic === "connections.changed");
    const rev = String(++this.rev);
    for (const sub of subs)
      this.deliver({ type: "event", subId: sub.id, rev, payload: { connection: id, task: null, rev } });
  }
  override send(frame: Uint8Array) {
    super.send(frame);
    const { method, id, params } = this.sent.at(-1)!;
    let result: unknown;
    switch (method) {
      case "connections.list":
        if (this.unavailable === "error") {
          queueMicrotask(() => this.deliver({ type: "response", id, error: { code: "internal" } }));
          return;
        }
        result = { items: this.unavailable ? [] : [this.c], next: null, rev: String(this.rev) };
        break;
      case "connections.history":
        result = { items: this.entry ? [this.entry.header] : [], more: false, rev: String(this.rev) };
        break;
      case "secrets.list":
        result = [];
        break;
      case "connections.task":
        if (this.locked) {
          queueMicrotask(() =>
            this.deliver({
              type: "response",
              id,
              error: { code: "connections.refused", detail: { reason: "secrets" } },
            }),
          );
          return;
        }
        result = this.entry;
        break;
      case "connections.remote":
        result = { tasks: [{ id: "r1", label: "하나", state: "inputRequired", contextId: "c1" }], next: null };
        break;
      case "connections.fetch":
        this.entry = task("looked-up");
        result = this.entry;
        break;
      case "connections.preview": {
        if (this.previewDelay) return;
        const intent = structuredClone(params as ConnectionIntent);
        if (intent.input?.message === "hidden") intent.input.message = "***";
        result = {
          intent,
          expect: "marker",
          endpoint: this.c.config.endpoint,
          protocol: this.c.config.protocol,
          operation: intent.input === null ? "cancel" : intent.previous ? "resume" : "send",
          threadId: this.entry?.snapshot.threadId ?? null,
          remoteId: this.entry?.snapshot.remoteId ?? null,
          masked: 1,
        };
        break;
      }
      case "connections.send":
      case "connections.cancel": {
        if (this.hold) return;
        const intent = (params as { intent: ConnectionIntent }).intent;
        if (this.locked && intent.input === null) {
          result = this.entry;
          break;
        }
        this.entry = task(intent.nonce);
        this.entry.header.origin = intent.origin;
        this.entry.header.previous = intent.previous;
        this.entry.header.delivery = "unconfirmed";
        this.entry.header.fault = "disconnected";
        result = this.entry;
        break;
      }
      default:
        return;
    }
    queueMicrotask(() => this.deliver({ type: "response", id, result }));
  }
}
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const click = async (name: string | RegExp) => {
  const el = await screen.findByRole("button", { name });
  await waitFor(() => expect(el).toBeEnabled());
  fireEvent.click(el);
};
async function setup(wire: Wire, origin: string | null = null) {
  render(
    <RpcProvider client={wire.client}>
      <ConnectionsDialog close={() => {}} origin={origin} />
    </RpcProvider>,
  );
  await click("연결1 열기");
}
test("no background probe, model call or listing and a read-only card stays read only", async () => {
  const wire = new Wire(link("a2a", false));
  await setup(wire);
  expect(screen.queryByRole("button", { name: "새 메시지" })).toBeNull();
  for (const method of ["probe", "send", "remote", "fetch"])
    expect(wire.requests("connections." + method)).toHaveLength(0);
  await click("원격 작업 조회");
  await click(/r1 가져오기/);
  expect(await screen.findByText("what next?")).toBeVisible();
  expect(screen.queryByRole("button", { name: /이어서 답하기|원격 취소/ })).toBeNull();
  expect(wire.request("connections.fetch").params).toEqual({ id, version: 1, remoteId: "r1", previous: null });
});
test("only the reviewed masked input can be sent and unconfirmed deliveries are not replayed", async () => {
  const wire = new Wire(link());
  await setup(wire, "here");
  await click("새 메시지");
  fireEvent.change(screen.getByLabelText("보낼 메시지"), { target: { value: "hidden" } });
  await click("전송 내용 확인");
  expect(await screen.findByText("***")).toBeVisible();
  expect(wire.requests("connections.send")).toHaveLength(0);
  await click("한 번 전송");
  expect((await screen.findAllByText(/결과 확인 필요/)).length).toBeGreaterThan(0);
  expect(wire.requests("connections.send")).toHaveLength(1);
  const sent = wire.request("connections.send");
  expect(sent.params).toEqual({
    expect: "marker",
    intent: {
      connection: id,
      version: 1,
      previous: null,
      previousUpdate: null,
      nonce: expect.any(String),
      origin: "here",
      input: { message: "***", answers: [] },
    },
  });
  expect(sent.clientRequestId).toBeTruthy();
  expect(screen.queryByRole("button", { name: "이어서 답하기" })).toBeNull();
  await act(async () => wire.change());
  expect(wire.requests("connections.send")).toHaveLength(1);
});
test("a changed destination invalidates review without moving the draft to a new target", async () => {
  const wire = new Wire(link());
  await setup(wire);
  await click("새 메시지");
  fireEvent.change(screen.getByLabelText("보낼 메시지"), { target: { value: "only there" } });
  await click("전송 내용 확인");
  expect(await screen.findByRole("button", { name: "한 번 전송" })).toBeVisible();
  expect(screen.getByText("only there")).toBeVisible();
  wire.c = { ...wire.c, version: 2, config: { ...wire.c.config, endpoint: "https://other.invalid/" } };
  await act(async () => wire.change());
  await waitFor(() => expect(screen.queryByRole("button", { name: "한 번 전송" })).toBeNull());
  expect(wire.requests("connections.send")).toHaveLength(0);
});
test("AG-UI resume names every interrupt exactly once without retransmitting thread messages", async () => {
  const wire = new Wire(link("agUi"));
  const e = task("old");
  e.header.remoteId = null;
  e.snapshot = {
    ...e.snapshot,
    threadId: "thread",
    runId: "run-1",
    remoteId: null,
    contextId: null,
    interrupts: ["x", "y"].map((id) => ({ id, reason: "선택 " + id, detail: "이어가기", expiresAt: null })),
  };
  wire.entry = e;
  await setup(wire);
  await click(/기록 열기/);
  await click("이어서 답하기");
  expect(button("전송 내용 확인")).toBeDisabled();
  fireEvent.change(screen.getByLabelText("x 답변"), { target: { value: "말" } });
  fireEvent.click(screen.getByLabelText("y 답변 취소"));
  await click("전송 내용 확인");
  await click("한 번 전송");
  expect(wire.request("connections.send").params).toMatchObject({
    intent: {
      previous: "old",
      previousUpdate: 2,
      input: {
        message: "",
        answers: [
          { id: "x", cancelled: false, payload: JSON.stringify("말") },
          { id: "y", cancelled: true, payload: null },
        ],
      },
    },
  });
  expect(JSON.stringify(wire.request("connections.send"))).not.toContain("what next?");
  expect(await screen.findByText(/서버의 처리 여부/)).toBeVisible();
});

test("a locked store retains a local AG-UI stop addressed to the exact pending key", async () => {
  const c = link("agUi");
  c.config.endpoint = "";
  c.config.write = false;
  c.info = null;
  const wire = new Wire(c);
  wire.locked = true;
  wire.entry = task("pending-stream");
  wire.entry.header.delivery = "pending";
  wire.entry.header.state = "working";
  wire.entry.header.remoteId = null;
  wire.entry.snapshot.remoteId = null;
  await setup(wire);
  await click("수신 중단");
  await click("대상 확인");
  await click("수신 중단 확정");
  expect(await screen.findByText(/저장한 내용을 확인하지 못했습니다/)).toBeVisible();
  expect(wire.request("connections.cancel").params).toMatchObject({
    intent: { previous: "pending-stream", previousUpdate: null, input: null },
  });
  expect(wire.requests("connections.send")).toHaveLength(0);
});

test("a masked endpoint replaces the editor even when the connection version did not change", async () => {
  const wire = new Wire(link());
  await setup(wire);
  await click("연결 편집");
  expect(await screen.findByDisplayValue(wire.c.config.endpoint)).toBeVisible();
  wire.c = { ...wire.c, info: null, config: { ...wire.c.config, endpoint: "", secretRef: null, write: false } };
  await act(async () => wire.change());
  await waitFor(() => expect(screen.queryByDisplayValue("https://example.invalid/v1")).toBeNull());
  expect(screen.queryByRole("button", { name: "저장 내용 확인" })).toBeNull();
  expect(wire.requests("connections.save")).toHaveLength(0);
});

test("re-masking the same revision also revokes the selection already collected", async () => {
  const wire = new Wire(link());
  wire.entry = task("old");
  await setup(wire);
  await click(/기록 열기/);
  fireEvent.click(await screen.findByRole("checkbox", { name: "답변 1 선택" }));
  await click("선택한 내용 가져오기");
  expect(await screen.findByRole("button", { name: "선택한 원문 복사" })).toBeVisible();
  wire.entry = {
    ...wire.entry,
    snapshot: { ...wire.entry.snapshot, events: [{ kind: "answer", id: null, name: null, text: "***" }] },
  };
  await act(async () => wire.change());
  await waitFor(() => expect(screen.queryByText("what next?")).toBeNull(), { timeout: 3500 });
  expect(screen.queryByRole("button", { name: "선택한 원문 복사" })).toBeNull();
  expect(screen.getByText("***")).toBeVisible();
});

test("an acknowledgement loss keeps a masked copy and resolves by reading the original nonce only", async () => {
  const wire = new Wire(link());
  wire.hold = true;
  await setup(wire);
  await click("새 메시지");
  fireEvent.change(screen.getByLabelText("보낼 메시지"), { target: { value: "hidden" } });
  await click("전송 내용 확인");
  await click("한 번 전송");
  const sent = wire.request("connections.send");
  const { intent } = sent.params as { intent: ConnectionIntent };
  await act(async () => wire.deliver({ type: "response", id: sent.id, error: { code: "result_unknown", detail: {} } }));
  expect(await screen.findByText("전송을 확인한 입력")).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "한 번 전송" })).toBeNull();
  expect(screen.queryByText("hidden")).toBeNull();
  expect(screen.getByText("***")).toBeInTheDocument();
  wire.entry = task(intent.nonce);
  await click("접수 기록 확인");
  await screen.findByText("what next?");
  expect(wire.request("connections.task").params).toEqual({ connection: id, task: intent.nonce });
  expect(wire.requests("connections.send")).toHaveLength(1);
});

function requestQuit() {
  const owner = new AbortController();
  const blocked = vi.fn();
  let result: Promise<boolean> | undefined;
  act(() => {
    result = prepareEditorQuit(owner.signal, blocked);
  });
  return { result, blocked, cancel: () => act(() => owner.abort()) };
}

test.each(["error", "missing"] as const)(
  "a connection list %s during quit must preserve the edited target and revoked permissions on rollback",
  async (unavailable) => {
    const wire = new Wire(link());
    render(<EditorQuitDialog />);
    await setup(wire);
    await click("연결 편집");
    fireEvent.change(screen.getByLabelText("연결 이름"), { target: { value: "변경한 연결" } });
    fireEvent.change(screen.getByLabelText("요청 URL"), { target: { value: "https://new.invalid/rpc" } });
    expect(screen.getByLabelText("쓰기 허용")).not.toBeChecked();
    const first = requestQuit();
    wire.unavailable = unavailable;
    await act(async () => wire.change());
    await screen.findByText("편집할 연결을 확인할 수 없습니다.");
    fireEvent.click(button("취소"));
    await expect(first.result).resolves.toBe(false);
    first.cancel();
    expect(screen.queryByRole("button", { name: "연결 저장" })).toBeNull();
    expect(screen.queryByLabelText("요청 URL")).toBeNull();
    expect(document.body.innerHTML).not.toContain("https://new.invalid/rpc");
    expect(document.body.innerHTML).not.toContain(wire.c.config.endpoint);
    const unavailableReview = requestQuit();
    expect(button("입력 버리고 종료")).toBeEnabled();
    unavailableReview.cancel();
    wire.unavailable = undefined;
    await act(async () => wire.change());
    expect(await screen.findByLabelText("연결 이름")).toHaveValue("변경한 연결");
    expect(screen.getByLabelText("요청 URL")).toHaveValue("https://new.invalid/rpc");
    expect(screen.getByLabelText("쓰기 허용")).not.toBeChecked();
    expect(screen.getByLabelText("인증에 사용할 비밀 이름")).toHaveValue("");
    const second = requestQuit();
    expect(button("입력 버리고 종료")).toBeEnabled();
    second.cancel();
    expect(wire.requests("connections.save")).toHaveLength(0);
  },
);

test("discarding an unverified connection keeps cached addresses hidden until a successful reload", async () => {
  const wire = new Wire(link());
  await setup(wire);
  await click("연결 편집");
  fireEvent.change(screen.getByLabelText("연결 이름"), { target: { value: "담당자 연결" } });
  wire.unavailable = "error";
  await act(async () => wire.change());
  await screen.findByText("편집할 연결을 확인할 수 없습니다.");
  expect(document.body.innerHTML).not.toContain(wire.c.config.endpoint);
  await click("편집 취소");
  await click("내용 버리기");
  expect(document.body.innerHTML).not.toContain(wire.c.config.endpoint);
  expect(screen.queryByRole("button", { name: "연결 편집" })).toBeNull();
  wire.unavailable = undefined;
  await click("다시 읽기");
  await screen.findByRole("button", { name: "연결 편집" });
  expect(document.body.innerHTML).toContain(wire.c.config.endpoint);
  expect(wire.requests("connections.save")).toHaveLength(0);
});

test.each(["닫기", "Escape", "편집 취소"])("a modified connection asks before local %s", async (action) => {
  const wire = new Wire(link());
  const close = vi.fn();
  render(
    <RpcProvider client={wire.client}>
      <ConnectionsDialog close={close} origin={null} />
    </RpcProvider>,
  );
  await click("연결1 열기");
  await click("연결 편집");
  await click("편집 취소");
  expect(screen.queryByText("작성한 내용 버리기")).toBeNull();
  await click("연결 편집");
  const name = screen.getByLabelText("연결 이름");
  fireEvent.change(name, { target: { value: "변경한 연결" } });
  if (action === "Escape") fireEvent.keyDown(document, { key: "Escape" });
  else await click(action);
  expect(close).not.toHaveBeenCalled();
  await click("계속 작성");
  expect(name).toHaveValue("변경한 연결");
  await click(action === "편집 취소" ? action : "닫기");
  await click("내용 버리기");
  if (action === "편집 취소") {
    expect(close).not.toHaveBeenCalled();
    expect(button("연결 편집")).toBeVisible();
  } else expect(close).toHaveBeenCalledOnce();
  expect(wire.requests("connections.save")).toHaveLength(0);
});

test.each(["new", "resume", "answers", "config"])(
  "external %s input is reviewed without saving or sending",
  async (kind) => {
    const wire = new Wire(link(kind === "answers" ? "agUi" : "a2a"));
    if (kind === "resume" || kind === "answers") wire.entry = task("prior");
    if (kind === "answers" && wire.entry) {
      wire.entry.header.remoteId = null;
      wire.entry.snapshot = {
        ...wire.entry.snapshot,
        remoteId: null,
        contextId: null,
        threadId: "ta",
        runId: "ra",
        interrupts: [{ id: "y", reason: "질문", detail: "답변", expiresAt: null }],
      };
    }
    render(<EditorQuitDialog />);
    await setup(wire);
    if (wire.entry) {
      await click(/기록 열기/);
      await click("이어서 답하기");
    } else await click(kind === "new" ? "새 메시지" : "연결 편집");
    const field = await screen.findByLabelText(
      kind === "config" ? "연결 이름" : kind === "answers" ? "y 답변" : "보낼 메시지",
    );
    const clean = requestQuit();
    expect(clean.result).toBeUndefined();
    clean.cancel();
    fireEvent.change(field, { target: { value: "보내지 않은 입력" } });
    const first = requestQuit();
    expect(screen.getByRole("dialog", { name: "저장하지 않은 입력이 있습니다" })).not.toHaveTextContent(
      "보내지 않은 입력",
    );
    fireEvent.click(button("취소"));
    await expect(first.result).resolves.toBe(false);
    first.cancel();
    expect(field).toHaveValue("보내지 않은 입력");
    const second = requestQuit();
    fireEvent.click(button("입력 버리고 종료"));
    await expect(second.result).resolves.toBe(true);
    expect(field.closest("[inert]")).not.toBeNull();
    fireEvent.change(field, { target: { value: "승인 이후 입력" } });
    second.cancel();
    expect(field).toHaveValue("보내지 않은 입력");
    expect(field.closest("[inert]")).toBeNull();
    for (const method of ["send", "preview", "save"]) expect(wire.requests("connections." + method)).toHaveLength(0);
  },
);

test("new connection registration survives quit cancellation and only the confirmed save clears the draft", async () => {
  const wire = new Wire(link());
  render(
    <RpcProvider client={wire.client}>
      <EditorQuitDialog />
      <ConnectionsDialog close={vi.fn()} origin={null} />
    </RpcProvider>,
  );
  await click("연결 등록");
  const name = screen.getByLabelText("연결 이름");
  fireEvent.change(name, { target: { value: "신규 연결" } });
  fireEvent.change(screen.getByLabelText("요청 URL"), { target: { value: "https://owned.invalid/rpc" } });
  const initial = requestQuit();
  fireEvent.click(button("취소"));
  await expect(initial.result).resolves.toBe(false);
  initial.cancel();
  expect(name).toHaveValue("신규 연결");
  expect(wire.requests("connections.save")).toHaveLength(0);
  await click("저장 내용 확인");
  await click("연결 저장");
  const saving = requestQuit();
  await expect(saving.result).resolves.toBe(false);
  expect(saving.blocked).toHaveBeenCalledOnce();
  saving.cancel();
  const input = wire.request("connections.save").params as SaveConnection;
  wire.c = { ...link("a2a", false), id: input.id, config: input.config, info: null, checkedMs: null };
  await act(async () => wire.reply("connections.save", wire.c));
  await screen.findByRole("button", { name: "연결 편집" });
  expect(screen.queryByText("작성한 내용 버리기")).toBeNull();
  const saved = requestQuit();
  expect(saved.result).toBeUndefined();
  saved.cancel();
  expect(wire.requests("connections.save")).toHaveLength(1);
  expect(wire.requests("connections.probe")).toHaveLength(0);
});

test("a pending external delivery blocks quit even when its editor is showing only the masked preview", async () => {
  const wire = new Wire(link());
  wire.hold = true;
  render(<EditorQuitDialog />);
  await setup(wire);
  await click("새 메시지");
  fireEvent.change(screen.getByLabelText("보낼 메시지"), { target: { value: "hidden" } });
  await click("전송 내용 확인");
  const send = await screen.findByRole("button", { name: "한 번 전송" });
  const approved = requestQuit();
  fireEvent.click(button("입력 버리고 종료"));
  await expect(approved.result).resolves.toBe(true);
  fireEvent.click(send);
  expect(wire.requests("connections.send")).toHaveLength(0);
  approved.cancel();
  await click("한 번 전송");
  const pending = requestQuit();
  await expect(pending.result).resolves.toBe(false);
  expect(pending.blocked).toHaveBeenCalledOnce();
  pending.cancel();
  await act(async () => wire.close());
  expect(wire.requests("connections.send")).toHaveLength(1);
});

test("an AG-UI response is preserved on a dismissed close and a busy preview locks every response", async () => {
  const wire = new Wire(link("agUi"));
  wire.entry = task("prior");
  wire.entry.header.remoteId = null;
  wire.entry.snapshot = {
    ...wire.entry.snapshot,
    remoteId: null,
    contextId: null,
    threadId: "ta",
    runId: "ra",
    interrupts: [{ id: "y", reason: "질문", detail: "답변", expiresAt: null }],
  };
  await setup(wire);
  await click(/기록 열기/);
  await click("이어서 답하기");
  fireEvent.change(screen.getByLabelText("y 답변"), { target: { value: "나중에 보낼 내용" } });
  await click("작성 취소");
  await click("계속 작성");
  expect(screen.getByLabelText("y 답변")).toHaveValue("나중에 보낼 내용");
  wire.previewDelay = true;
  await click("전송 내용 확인");
  expect(screen.getByLabelText("y 답변")).toBeDisabled();
  expect(screen.getByLabelText("y 답변 취소")).toBeDisabled();
  expect(wire.requests("connections.send")).toHaveLength(0);
});
