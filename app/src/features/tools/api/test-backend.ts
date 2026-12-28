/** 화면 시험용 가짜 데몬: 메모리 파일·digest CAS·송신 기록. */
import { vi } from "vitest";
import type {
  AppendResponseNote,
  CollectionExpect,
  CollectionRoot,
  GrpcCall,
  GrpcCatalog,
  GrpcEvent,
  GrpcTarget,
  HistoryPage,
  McpConnect,
  McpEvent,
  McpInput,
  NoteTree,
  RealtimeEvent,
  ResponseNoteTarget,
  SendRequest,
  SseOpen,
  WsInput,
  WsOpen,
} from "../../../rpc/gen/rpc";
import type { MutationAttempt } from "../../../rpc/mutationAttempt";
import {
  type ApiBackend,
  type LineHandlers,
  type RealtimeHandlers,
  type SendAuthorization,
  SendFailure,
  type SentResponse,
} from "./backend";

const key = (root: CollectionRoot, path: string) => `${root.kind === "project" ? root.projectId : "~"}:${path}`;

export function textResponse(body: string, status = 200, extra: Partial<SentResponse> = {}): SentResponse {
  return {
    historyId: "h1",
    sentAtMs: 1_700_000_000_000,
    status,
    reason: status === 200 ? "OK" : "Error",
    httpVersion: "HTTP/1.1",
    headers: [{ name: "content-type", value: "application/json" }],
    body: new TextEncoder().encode(body),
    truncated: false,
    elapsedMs: 12,
    sizeBytes: body.length,
    binary: false,
    ...extra,
  };
}

/** 가짜 실시간 세션: 시험이 데몬 이벤트를 넣고(`emit`) 화면이 보낸 입력·닫기를 확인한다. */
export class FakeRealtime {
  sent: WsInput[] = [];
  closed = false;
  constructor(
    readonly method: "ws" | "sse",
    readonly params: WsOpen | SseOpen,
    private handlers: RealtimeHandlers,
  ) {}
  emit(event: RealtimeEvent) {
    this.handlers.onEvent(event);
  }
  end() {
    this.handlers.onEnd();
  }
}

/** 가짜 gRPC 호출·MCP 연결: 시험이 이벤트를 넣고 화면이 보낸 입력·닫기를 본다. */
export class FakeStream<E, P, I = never> {
  sent: I[] = [];
  closed = false;
  constructor(
    readonly params: P,
    private handlers: LineHandlers<E>,
  ) {}
  emit(event: E) {
    this.handlers.onEvent(event);
  }
  end() {
    this.handlers.onEnd();
  }
  close() {
    if (this.closed) return;
    this.closed = true;
    this.handlers.onEnd();
  }
}

export class FakeBackend implements ApiBackend {
  noteTargets = vi.fn(
    async (_cursor: string | null): Promise<NoteTree> => ({
      rev: "1",
      items: [{ path: "chosen.md", title: "고른 노트", dir: false }],
      nextCursor: null,
      truncated: false,
      incomplete: false,
    }),
  );
  newSelectionAttempt = () => ({ requestId: crypto.randomUUID(), sentAt: Date.now() });
  selectResponseTarget = vi.fn(async (target: ResponseNoteTarget, _attempt: MutationAttempt) => ({
    selection: "a".repeat(32),
    path: target.kind === "daily" ? "daily/today.md" : target.path,
    target,
  }));
  appendResponse = vi.fn(async (params: AppendResponseNote) => ({
    path: "chosen.md",
    operationId: params.operationId,
    rev: { hash: "saved", size: 1, mtimeNs: "1", ino: "1" },
  }));
  files = new Map<string, { text: string; digest: string }>();
  secrets = new Map<string, string>();
  reviewed = new Set<string>();
  failWrite = new Set<string>();
  private next = 0;
  reply: (
    request: SendRequest,
    signal: AbortSignal,
    onAuthorize?: (event: SendAuthorization | null) => void,
  ) => Promise<SentResponse> = async () => textResponse("{}");

  seed(root: CollectionRoot, path: string, text: string, digest = `d${++this.next}`) {
    this.files.set(key(root, path), { text, digest });
    return digest;
  }
  text(root: CollectionRoot, path: string) {
    return this.files.get(key(root, path))?.text;
  }
  list = vi.fn(async (root: CollectionRoot) => ({
    root,
    items: [...this.files]
      .filter(([k]) => k.startsWith(key(root, "")))
      .map(([k, file]) => ({
        path: k.slice(key(root, "").length),
        size: file.text.length,
        digest: file.digest,
        reviewed: root.kind === "personal" || this.reviewed.has(`${k}@${file.digest}`),
        unreadable: false,
      })),
    truncated: false,
  }));
  read = vi.fn(async (root: CollectionRoot, path: string) => {
    const file = this.files.get(key(root, path));
    if (!file) throw new SendFailure("api.collection_not_found");
    const reviewed = root.kind === "personal" || this.reviewed.has(`${key(root, path)}@${file.digest}`);
    return { text: file.text, digest: file.digest, reviewed };
  });
  write = vi.fn(async (root: CollectionRoot, path: string, text: string, expect: CollectionExpect) => {
    const current = this.files.get(key(root, path));
    if (this.failWrite.has(path)) throw new SendFailure("api.collection_conflict", { digest: null });
    if (expect.kind === "absent" ? current : current?.digest !== expect.digest)
      throw new SendFailure("api.collection_conflict", { digest: current?.digest ?? null });
    const digest = `d${++this.next}`;
    this.files.set(key(root, path), { text, digest });
    // 데몬과 같다: 쓰기는 검토를 기록하지 않는다(검토는 `review`로만).
    return { digest, rev: String(this.next) };
  });
  remove = vi.fn(async (root: CollectionRoot, path: string, digest: string) => {
    const current = this.files.get(key(root, path));
    if (!current || current.digest !== digest)
      throw new SendFailure("api.collection_conflict", { digest: current?.digest ?? null });
    this.files.delete(key(root, path));
  });
  review = vi.fn(async (root: CollectionRoot, path: string, digest: string) => {
    this.reviewed.add(`${key(root, path)}@${digest}`);
  });
  send = vi.fn((request: SendRequest, signal: AbortSignal, onAuthorize?: (event: SendAuthorization | null) => void) =>
    this.reply(request, signal, onAuthorize),
  );
  history = vi.fn(async (): Promise<HistoryPage> => ({ items: [], next: null }));
  historyBody = vi.fn(async () => "");
  realtime: FakeRealtime[] = [];
  rejectOpen: SendFailure | null = null;
  private open(method: "ws" | "sse", params: WsOpen | SseOpen, handlers: RealtimeHandlers) {
    if (this.rejectOpen) return Promise.reject(this.rejectOpen);
    const session = new FakeRealtime(method, params, handlers);
    this.realtime.push(session);
    return Promise.resolve({
      send: (input: WsInput) => session.sent.push(input),
      close: () => {
        if (session.closed) return;
        session.closed = true;
        handlers.onEnd();
      },
    });
  }
  openWs = vi.fn((params: WsOpen, handlers: RealtimeHandlers) => this.open("ws", params, handlers));
  openSse = vi.fn((params: SseOpen, handlers: RealtimeHandlers) => this.open("sse", params, handlers));
  secretNames = vi.fn(async () => [...this.secrets.keys()]);
  setSecret = vi.fn(async (name: string, value: string) => {
    this.secrets.set(name, value);
  });
  grpcCatalog: GrpcCatalog = { source: "reflection", services: [] };
  grpcDescribe = vi.fn(async (_params: GrpcTarget) => {
    if (this.rejectOpen) throw this.rejectOpen;
    return this.grpcCatalog;
  });
  grpcCalls: FakeStream<GrpcEvent, GrpcCall>[] = [];
  openGrpc = vi.fn(async (params: GrpcCall, handlers: LineHandlers<GrpcEvent>) => {
    if (this.rejectOpen) throw this.rejectOpen;
    const call = new FakeStream<GrpcEvent, GrpcCall>(params, handlers);
    this.grpcCalls.push(call);
    return { close: () => call.close() };
  });
  mcp: FakeStream<McpEvent, McpConnect, McpInput>[] = [];
  /** 데몬과 같다: 프로젝트 파일 출처는 그 digest가 지금 파일이고 이 PC에서 검토했을 때만 연다. */
  openMcp = vi.fn(async (params: McpConnect, handlers: LineHandlers<McpEvent>) => {
    if (this.rejectOpen) throw this.rejectOpen;
    const source = params.source;
    if (source.kind === "file") {
      const current = this.files.get(key(source.root, source.path));
      if (!current || current.digest !== source.digest)
        throw new SendFailure("api.collection_conflict", { digest: current?.digest ?? null });
      if (source.root.kind === "project" && !this.reviewed.has(`${key(source.root, source.path)}@${source.digest}`))
        throw new SendFailure("api.review_required");
    }
    const session = new FakeStream<McpEvent, McpConnect, McpInput>(params, handlers);
    this.mcp.push(session);
    return { send: (input: McpInput) => session.sent.push(input), close: () => session.close() };
  });
}
