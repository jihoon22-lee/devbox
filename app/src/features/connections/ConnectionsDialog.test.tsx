import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { AgentConnection, ConnectionIntent, ExternalProtocol, ExternalTask } from "../../rpc/gen/rpc";
import { RpcProvider } from "../../rpc/RpcProvider";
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
        result = { items: [this.c], next: null, rev: String(this.rev) };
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
