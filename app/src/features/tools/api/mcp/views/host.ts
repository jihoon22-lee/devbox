import type { McpViewEvent, McpViewInput } from "../../../../../rpc/gen/rpc";
import type { ViewSession } from "./link";
import type { NativeEvent, ViewWindow, WindowAction } from "./native";
import {
  bytes,
  error,
  type Fields,
  failure,
  fields,
  initialized,
  isId,
  message,
  notify,
  type Opened,
  ok,
  type Prompt,
  parseObject,
  type RequestId,
  ready,
  resource,
  type Source,
  size,
  supported,
  tool,
} from "./protocol";

export interface ViewState {
  phase: "opening" | "ready" | "closing" | "closed" | "failed";
  notice?: string;
  prompt?: Prompt;
  busy?: boolean;
  uncertain?: boolean;
}
type Approval = Extract<McpViewEvent, { type: "approval" }>;
type Job = { id: RequestId; abort: AbortController; approval?: Approval; dispatched?: boolean; hidden?: boolean };

export class ViewHost {
  private state: ViewState = { phase: "opening" };
  private stage: "new" | "resource" | "proxy" | "initialize" | "initialized" | "ready" | "teardown" | "ended" = "new";
  private binding?: Opened;
  private unregister?: () => void;
  private job?: Job;
  private opening = new AbortController();
  private handshake?: ReturnType<typeof setTimeout>;
  private resizing?: ReturnType<typeof setTimeout>;
  private size = { width: 720, height: 540 };
  private seen = new Set<RequestId>();
  private endingId = "";
  private reason?: Error;
  private window = false;
  private writes = Promise.resolve();
  private pendingWrites = 0;
  private rate = { start: 0, seen: 0 };
  constructor(
    private link: ViewSession,
    private port: ViewWindow,
    private source: Source,
    private update: (state: ViewState) => void,
  ) {}
  private set(part: Partial<ViewState>) {
    this.state = { ...this.state, ...part };
    this.update(this.state);
  }
  private finish(reason: unknown = this.reason) {
    if (this.stage === "ended") return;
    this.stage = "ended";
    clearTimeout(this.handshake);
    clearTimeout(this.resizing);
    this.unregister?.();
    this.opening.abort();
    const uncertain = this.state.uncertain || !!this.job?.dispatched;
    this.job?.abort.abort();
    this.job = undefined;
    const app = this.binding;
    this.binding = undefined;
    if (app) void this.link.ask({ type: "close", view: app.view }).catch(() => {});
    if (this.window) void this.port.action({ type: "close" }).catch(() => {});
    this.set({
      phase: reason ? "failed" : "closed",
      notice: reason ? failure(reason) : undefined,
      busy: false,
      prompt: undefined,
      uncertain,
    });
  }
  dispose() {
    this.close();
  }
  /** Invalidate approval synchronously, before sending the optional teardown request. */
  close(reason?: Error) {
    if (this.stage === "ended" || this.stage === "teardown") return;
    this.reason = reason;
    if (this.stage !== "ready") return this.finish();
    this.stage = "teardown";
    this.set({
      phase: "closing",
      prompt: undefined,
      busy: false,
      uncertain: this.state.uncertain || !!this.job?.dispatched,
    });
    this.job?.abort.abort();
    this.job = undefined;
    clearTimeout(this.resizing);
    this.unregister?.();
    this.unregister = undefined;
    const app = this.binding;
    this.binding = undefined;
    if (app) void this.link.ask({ type: "close", view: app.view }).catch(() => {});
    this.endingId = crypto.randomUUID();
    this.post({ ...notify("ui/resource-teardown"), id: this.endingId }, true);
    this.handshake = setTimeout(() => this.finish(), 1200);
  }
  start() {
    if (this.stage !== "new") return;
    this.stage = "resource";
    this.unregister = this.link.listen((id) => {
      if (!id || !this.binding || this.binding.view === id) this.close(new Error("view_session"));
    });
    if (!this.opening.signal.aborted) void this.open().catch((e) => this.finish(e));
  }
  private async open() {
    const { uri, resultId, tool } = this.source;
    if (!resource(uri)) throw new Error("view_resource");
    const received = await this.link.ask({ type: "open", uri, resultId }, this.opening.signal);
    if (received.type !== "opened") throw new Error("view_protocol");
    if (this.opening.signal.aborted) {
      void this.link.ask({ type: "close", view: received.view }).catch(() => {});
      return;
    }
    this.binding = received;
    if (
      received.uri !== uri ||
      received.tool !== tool ||
      !received.view ||
      !received.html ||
      bytes(received.html) > 393216
    )
      throw new Error("view_resource");
    parseObject(received.inputJson);
    parseObject(received.resultJson);
    this.stage = "proxy";
    this.window = true;
    this.handshake = setTimeout(() => this.finish(new Error("view_unavailable")), 35000);
    await this.port.open((event) => this.receive(event));
  }
  private action(command: WindowAction, teardown = false) {
    if (this.pendingWrites >= 20) {
      this.finish(new Error("view_busy"));
      return Promise.resolve();
    }
    this.pendingWrites++;
    // Preserve initialize → input → result order across asynchronous native calls.
    this.writes = this.writes
      .then(() => {
        if (this.stage !== "ended" && (teardown || this.stage !== "teardown")) return this.port.action(command);
      })
      .catch((e) => this.finish(e))
      .finally(() => {
        this.pendingWrites--;
      });
    return this.writes;
  }
  private post(data: Fields, teardown = false) {
    const json = JSON.stringify(data);
    if (bytes(json) > 1048576) return this.finish(new Error("view_too_large"));
    void this.action({ type: "send", json }, teardown);
  }
  private receive(event: NativeEvent) {
    if (this.stage === "ended") return;
    if (event.type === "closed") return this.finish();
    if (event.type !== "message") return this.finish(new Error("view_unavailable"));
    try {
      const now = performance.now();
      if (now - this.rate.start >= 1000) this.rate = { start: now, seen: 0 };
      if (++this.rate.seen > 240) throw new Error("view_busy");
      const frame = parseObject(event.json, 1048576);
      if (frame.jsonrpc !== "2.0") throw new Error("view_protocol");
      if (this.stage === "teardown") {
        if (frame.id === this.endingId && !frame.method) this.finish();
        return;
      }
      const params = frame.params === undefined ? {} : frame.params;
      if (
        !fields(params) ||
        typeof frame.method !== "string" ||
        Object.hasOwn(frame, "result") ||
        Object.hasOwn(frame, "error")
      )
        throw new Error("view_protocol");
      const { method, id } = frame;
      if (id !== undefined) {
        if (!isId(id) || this.seen.size >= 512) throw new Error("view_protocol");
        if (this.seen.has(id)) return;
        this.seen.add(id);
      }
      if (this.stage !== "ready") return this.initialize(method, id, params);
      if (id === undefined) return this.notification(method, params);
      this.request(id, method, params);
    } catch (e) {
      this.finish(e);
    }
  }
  private initialize(method: string, id: RequestId | undefined, params: Fields) {
    const app = this.binding;
    if (!app) throw new Error("view_stale");
    if (this.stage === "proxy" && method === ready && id === undefined) {
      this.stage = "initialize";
      clearTimeout(this.handshake);
      this.handshake = setTimeout(() => this.finish(new Error("view_protocol")), 20000);
      this.post(notify("ui/notifications/sandbox-resource-ready", { html: app.html, csp: {}, permissions: {} }));
      return;
    }
    if (this.stage === "initialize" && method === "ui/initialize" && id !== undefined && supported(params)) {
      this.stage = "initialized";
      this.post(ok(id, initialized()));
      return;
    }
    if (this.stage === "initialized" && method === "ui/notifications/initialized" && id === undefined) {
      clearTimeout(this.handshake);
      this.stage = "ready";
      this.post(notify("ui/notifications/tool-input", { arguments: parseObject(app.inputJson) }));
      this.post(notify("ui/notifications/tool-result", parseObject(app.resultJson)));
      this.set({ phase: "ready" });
      return;
    }
    throw new Error("view_protocol");
  }
  private notification(method: string, params: Fields) {
    if (method === "ui/notifications/size-changed") {
      const next = size(params, this.size);
      if (this.size.width === next.width && this.size.height === next.height) return;
      this.size = next;
      this.resizing ??= setTimeout(() => {
        this.resizing = undefined;
        if (this.stage === "ready") void this.action({ type: "resize", ...this.size });
      }, 120);
    }
    if (method === "notifications/cancelled" && this.job?.id === params.requestId) this.cancel();
  }
  private request(id: RequestId, method: string, params: Fields) {
    const view = this.binding?.view;
    if (!view) throw new Error("view_stale");
    if (method === "ping") return this.post(ok(id));
    if (this.job || this.state.uncertain) return this.post(error(id, -32000, "View is busy or delivery is uncertain"));
    let input: McpViewInput | undefined;
    let text: string | undefined;
    if (method === "tools/list" || method === "resources/list") {
      if (!params.cursor) input = { type: "list", view, what: method === "tools/list" ? "tools" : "resources" };
    } else if (method === "resources/read") {
      if (resource(params.uri)) input = { type: "read", view, uri: params.uri };
    } else if (method === "tools/call") {
      const t = tool(params);
      if (t) input = { type: "prepare", view, ...t };
    } else if (method === "ui/message") {
      text = message(params);
    } else return this.post(error(id, -32601, "Unsupported method"));
    if (!input && !text) return this.post(error(id, -32602, "Invalid or unsupported parameters"));
    const job: Job = { id, abort: new AbortController() };
    this.job = job;
    this.set({ busy: true, notice: undefined });
    if (text) void this.confirm(job, { kind: "message", text });
    else if (input) void this.execute(job, input);
  }
  private current(job: Job) {
    return this.stage === "ready" && this.job === job && !job.abort.signal.aborted;
  }
  private async confirm(job: Job, prompt: Prompt) {
    job.hidden = true;
    await this.action({ type: "visible", show: false });
    if (this.current(job)) this.set({ prompt, busy: false });
  }
  private async execute(job: Job, action: McpViewInput) {
    try {
      const reply = await this.link.ask(action, job.abort.signal, () => {
        job.dispatched = false;
      });
      if (!this.current(job)) return;
      if (reply.view !== this.binding?.view) return this.finish(new Error("view_stale"));
      if (action.type === "prepare") {
        if (
          reply.type !== "approval" ||
          reply.name !== action.name ||
          reply.argumentsJson !== action.argumentsJson ||
          !reply.expect
        )
          return this.finish(new Error("view_approval"));
        job.approval = reply;
        return void this.confirm(job, { kind: "tool", name: action.name, argumentsJson: action.argumentsJson });
      }
      if (reply.type !== "result") throw new Error("view_protocol");
      job.dispatched = false;
      const result = parseObject(reply.json);
      this.complete(job, action.type === "dismiss" ? error(job.id, -32000, "Declined") : ok(job.id, result));
    } catch (e) {
      if (!this.current(job)) return;
      if (action.type === "approve" && e instanceof Error && e.message === "view_busy") {
        // Only a pre-dispatch refusal can return view_busy. A local refusal
        // did not reach the daemon, so explicitly discard the unused grant.
        job.dispatched = false;
        const { view, expect } = action;
        void this.link.ask({ type: "dismiss", view, expect }).catch(() => {});
      }
      if (
        e instanceof Error &&
        ["view_stale", "view_session", "tool_list_changed", "view_approval", "view_number"].includes(e.message)
      ) {
        if (e.message === "view_approval") job.dispatched = false;
        return this.finish(e);
      }
      this.set({ notice: failure(e), uncertain: !!job.dispatched });
      this.complete(job, error(job.id, -32000, "Operation could not be confirmed"));
    }
  }
  private complete(job: Job, reply: Fields) {
    if (!this.current(job)) return;
    this.job = undefined;
    this.set({ busy: false, prompt: undefined });
    this.post(reply);
    if (job.hidden && !this.state.uncertain) void this.action({ type: "visible", show: true });
  }
  /** Only a live object in the Devbox prompt can approve this request. */
  active(prompt: Prompt) {
    return this.stage === "ready" && this.state.prompt === prompt && !!this.job;
  }
  decide(prompt: Prompt, allow: boolean) {
    const job = this.job;
    if (!job || !this.current(job) || this.state.prompt !== prompt) return;
    this.set({ prompt: undefined, busy: true });
    if (prompt.kind === "message") return this.complete(job, allow ? ok(job.id) : error(job.id, -32000, "Declined"));
    const approved = job.approval;
    if (!approved) return this.finish(new Error("view_stale"));
    const { view, expect, name, argumentsJson } = approved;
    job.approval = undefined;
    job.dispatched = allow;
    void this.execute(
      job,
      allow ? { type: "approve", view, expect, name, argumentsJson } : { type: "dismiss", view, expect },
    );
  }
  cancel() {
    const job = this.job;
    if (!job || !this.current(job)) return;
    job.abort.abort();
    const approval = job.approval;
    if (approval) void this.link.ask({ type: "dismiss", view: approval.view, expect: approval.expect }).catch(() => {});
    this.job = undefined;
    this.set({ busy: false, prompt: undefined, uncertain: !!job.dispatched });
    this.post(error(job.id, -32800, "Cancelled"));
    if (job.hidden && !job.dispatched) void this.action({ type: "visible", show: true });
  }
}
