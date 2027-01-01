import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { McpViewEvent, McpViewInput } from "../../../../../rpc/gen/rpc";
import { ViewHost, type ViewState } from "./host";
import { ViewLink, type ViewSession } from "./link";
import type { NativeEvent, WindowAction } from "./native";

const uri = "ui://page";
const key = "view-1";
const args = { entry: 4 };
const result = { content: [{ type: "text", text: "ok" }] };
const payload = { resultId: "m2", uri, tool: "report" };
const app = {
  type: "opened" as const,
  view: key,
  tool: "report",
  uri,
  html: "<p>owned</p>",
  inputJson: JSON.stringify(args),
  resultJson: JSON.stringify(result),
};
const init = { protocolVersion: "2026-01-26", appInfo: { name: "chart", version: "2" }, appCapabilities: {} };
const invoke = (id: number, method: string, params: unknown = {}) => ({ jsonrpc: "2.0", method, params, id });
const call = invoke(21, "tools/call", { name: "mark", arguments: { n: 1 } });
const notify = (method: string, params: unknown = {}) => ({ jsonrpc: "2.0", method, params });
const flush = async () => {
  await vi.advanceTimersByTimeAsync(1);
};

function setup(wire?: ViewSession) {
  const actions: WindowAction[] = [];
  const messages: Record<string, unknown>[] = [];
  let receive = (e: NativeEvent) => {
    void e;
  };
  let ended = (id?: string) => {
    void id;
  };
  const open = vi.fn(async (fn: typeof receive) => {
    receive = fn;
  });
  const action = vi.fn(async (message: WindowAction) => {
    actions.push(message);
    if (message.type === "send") messages.push(JSON.parse(message.json));
  });
  const responder = async (input: McpViewInput): Promise<McpViewEvent> => {
    switch (input.type) {
      case "open":
        return app;
      case "close":
        return { type: "closed", view: key };
      case "prepare":
        return {
          type: "approval",
          view: key,
          expect: "review-only",
          argumentsJson: input.argumentsJson,
          name: input.name,
        };
      default:
        return { type: "result", view: key, json: JSON.stringify(result) };
    }
  };
  const ask = vi.fn(responder);
  const link: ViewSession = {
    ask,
    listen(onEnd) {
      ended = onEnd;
      return () => {
        ended = () => {};
      };
    },
  };
  const states: ViewState[] = [];
  const host = new ViewHost(wire ?? link, { open, action }, payload, (s) => states.push(s));
  const send = async (data: unknown) => {
    receive({ type: "message", json: JSON.stringify(data) });
    await flush();
  };
  const begin = async () => {
    host.start();
    await flush();
    await send(notify("ui/notifications/sandbox-proxy-ready"));
    await send(invoke(1, "ui/initialize", init));
  };
  const ready = async () => {
    await begin();
    await send(notify("ui/notifications/initialized"));
  };
  return {
    start: () => host.start(),
    host,
    ask,
    open,
    action,
    actions,
    messages,
    send,
    begin,
    ready,
    states,
    get state() {
      return states.at(-1)!;
    },
    end: (id?: string) => ended(id),
    windowGone: () => receive({ type: "closed" }),
    commands: () => ask.mock.calls.map(([cmd]) => cmd),
  };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

it("declines a view that would change an integer in the original input or structured result", async () => {
  for (const field of ["inputJson", "resultJson"]) {
    const f = setup();
    f.ask.mockResolvedValueOnce({ ...app, [field]: '{"body":[{"ticketId":9007199254740993}]}' });
    f.start();
    await flush();
    expect(f.open).not.toHaveBeenCalled();
    expect(f.state.phase).toBe("failed");
    expect(f.commands().filter((a) => a.type === "close")).toHaveLength(1);
  }
  const supported = setup();
  supported.ask.mockResolvedValueOnce({ ...app, inputJson: '{"upper":9007199254740991,"id":"9007199254740993"}' });
  await supported.ready();
  expect(supported.messages[2]).toMatchObject({
    method: "ui/notifications/tool-input",
    params: { arguments: { upper: Number.MAX_SAFE_INTEGER, id: "9007199254740993" } },
  });
});

it("a large number in an acknowledged follow-up closes the view without reporting a lost delivery", async () => {
  const f = setup();
  await f.ready();
  await f.send(call);
  f.ask.mockResolvedValueOnce({
    type: "result",
    view: key,
    json: '{"structuredContent":{"ticketId":9007199254740993}}',
  });
  f.host.decide(f.state.prompt!, true);
  await flush();
  expect(f.state.phase).toBe("failed");
  expect(f.state.notice).toContain("JSON");
  expect(f.state.uncertain).toBe(false);
  expect(f.messages.some((m) => m.id === 21)).toBe(false);
  expect(f.commands().filter((a) => a.type === "approve")).toHaveLength(1);
  expect(f.actions.at(-1)).toEqual({ type: "close" });
});

it.each([
  [-32602, false],
  [-32001, true],
] as const)(
  "a refusal and view closure in the same batch preserve the wire outcome for code %i",
  async (code, uncertain) => {
    let n = 0;
    const link: ViewLink = new ViewLink(
      () => String(++n),
      (input) => {
        if (input.type !== "view") throw new Error("unexpected cancellation");
        const { id, action } = input;
        if (action.type === "open") link.consume({ type: "view", id, event: app });
        if (action.type === "prepare")
          link.consume({
            type: "view",
            id,
            event: {
              type: "approval",
              name: action.name,
              argumentsJson: action.argumentsJson,
              view: key,
              expect: "once",
            },
          });
        if (action.type === "approve") {
          link.consume({ type: "error", id, code, message: "tool_list_changed" });
          link.consume({ type: "view", id: "", event: { type: "closed", view: key } });
        }
      },
    );
    const f = setup(link);
    await f.ready();
    await f.send(call);
    f.host.decide(f.state.prompt!, true);
    await vi.advanceTimersByTimeAsync(1250);
    expect(f.state.phase).toBe("failed");
    expect(f.state.uncertain).toBe(uncertain);
    expect(f.actions.at(-1)).toEqual({ type: "close" });
  },
);

it("initializes only a bound resource; no tool input before initialized", async () => {
  const f = setup();
  await f.begin();
  expect(f.commands()).toEqual([{ type: "open", resultId: "m2", uri }]);
  expect(f.messages).toHaveLength(2);
  expect(f.messages[0]).toMatchObject({
    method: "ui/notifications/sandbox-resource-ready",
    params: { html: app.html },
  });
  expect(f.messages[1]).toMatchObject({
    id: 1,
    result: {
      protocolVersion: init.protocolVersion,
      hostInfo: { name: "Devbox" },
      hostCapabilities: { serverTools: {}, serverResources: {} },
    },
  });
  expect(JSON.stringify(f.messages)).not.toContain("review-only");
  await f.send(notify("ui/notifications/initialized"));
  expect(f.messages.slice(2)).toMatchObject([
    { method: "ui/notifications/tool-input", params: { arguments: args } },
    { method: "ui/notifications/tool-result", params: result },
  ]);
  expect(f.state.phase).toBe("ready");
});

it("hides the native window during trusted confirmation, approves one exact payload once", async () => {
  const f = setup();
  await f.ready();
  await f.send(call);
  const approval = f.state.prompt!;
  expect(approval).toMatchObject({ kind: "tool", name: "mark", argumentsJson: '{"n":1}' });
  expect(f.actions.at(-1)).toEqual({ type: "visible", show: false });
  expect(f.commands().map((a) => a.type)).toEqual(["open", "prepare"]);
  f.host.decide({ ...approval }, true);
  expect(f.commands()).toHaveLength(2);
  f.host.decide(approval, true);
  f.host.decide(approval, true);
  await flush();
  expect(f.commands().slice(2)).toEqual([
    { type: "approve", view: key, name: "mark", argumentsJson: '{"n":1}', expect: "review-only" },
  ]);
  expect(f.messages.at(-1)).toMatchObject({ id: 21, result });
  expect(JSON.stringify(f.messages)).not.toContain("review-only");
  await f.send(call);
  expect(f.commands()).toHaveLength(3);
  expect(f.state.prompt).toBeUndefined();
});
it("cancel, disconnect, another view and a changed tool cannot reuse a permission", async () => {
  const f = setup();
  await f.ready();
  f.end("some-other-view");
  await f.send(call);
  const first = f.state.prompt!;
  await f.send(notify("notifications/cancelled", { requestId: 21 }));
  expect(f.commands().at(-1)).toMatchObject({ type: "dismiss", view: key, expect: "review-only" });
  f.host.decide(first, true);
  await f.send({ ...call, id: 22 });
  const second = f.state.prompt!;
  f.end(key);
  f.host.decide(second, true);
  await flush();
  expect(f.messages.at(-1)?.method).toBe("ui/resource-teardown");
  await vi.advanceTimersByTimeAsync(1250);
  expect(f.commands().filter((c) => c.type === "approve")).toEqual([]);
  expect(f.actions.at(-1)).toEqual({ type: "close" });
});
it("does not offer an approval if arguments or label changed in transit", async () => {
  const f = setup();
  await f.ready();
  f.ask.mockResolvedValueOnce({ type: "approval", expect: "other", view: key, name: "remove", argumentsJson: "{}" });
  await f.send(call);
  expect(f.state.prompt).toBeUndefined();
  expect(f.commands().some((a) => a.type === "approve")).toBe(false);
  expect(f.state.phase).toBe("failed");
});
it("discards a grant refused as busy before dispatch and needs a new confirmation", async () => {
  const f = setup();
  await f.ready();
  await f.send(call);
  const original = f.state.prompt!;
  f.ask.mockRejectedValueOnce(new Error("view_busy"));
  f.host.decide(original, true);
  await flush();
  expect(f.state.phase).toBe("ready");
  expect(f.state.uncertain).toBe(false);
  expect(f.commands().at(-1)).toEqual({ type: "dismiss", view: key, expect: "review-only" });
  expect(f.actions.at(-1)).toEqual({ type: "visible", show: true });
  f.host.decide(original, true);
  expect(f.commands().filter((c) => c.type === "approve")).toHaveLength(1);
  await f.send({ ...call, id: 22 });
  expect(f.state.prompt).toMatchObject({ kind: "tool", name: "mark" });
});

it("supports same-connection reads, bounded resizing, and draft consent without forwarding unknown methods", async () => {
  const f = setup();
  await f.ready();
  await f.send(invoke(2, "resources/read", { uri: "ui://data" }));
  await f.send(invoke(3, "resources/read", { uri: "file:///tmp/none" }));
  await f.send(invoke(4, "tools/list"));
  await f.send(invoke(5, "ui/open-link", { url: "https://example.invalid" }));
  await f.send(invoke(6, "agents.start"));
  expect(f.commands().slice(1)).toEqual([
    { type: "read", view: key, uri: "ui://data" },
    { type: "list", view: key, what: "tools" },
  ]);
  for (const id of [3, 5, 6]) expect(f.messages.find((m) => m.id === id)).toHaveProperty("error");
  await f.send(notify("ui/notifications/size-changed", { height: 560, width: 750 }));
  await vi.advanceTimersByTimeAsync(250);
  expect(f.actions).toContainEqual({ type: "resize", width: 750, height: 560 });
  expect(f.actions.filter((a) => a.type === "visible")).toHaveLength(0);
  await f.send(invoke(7, "ui/message", { role: "user", content: { type: "text", text: "사용자 선택" } }));
  const message = f.state.prompt!;
  expect(message).toMatchObject({ kind: "message", text: "사용자 선택" });
  f.host.decide(message, false);
  await flush();
  expect(f.messages.at(-1)).toHaveProperty("error");
  expect(f.commands()).toHaveLength(3);
});
it("a teardown revokes pending approvals before the view has a chance to reply", async () => {
  const f = setup();
  await f.ready();
  await f.send(call);
  const p = f.state.prompt!;
  f.host.close();
  f.host.decide(p, true);
  await flush();
  const req = f.messages.find((m) => m.method === "ui/resource-teardown");
  expect(req?.id).toBeDefined();
  await f.send({ jsonrpc: "2.0", id: req?.id, result: {} });
  expect(f.actions.at(-1)).toEqual({ type: "close" });
  expect(f.commands().some((a) => a.type === "approve")).toBe(false);
  expect(f.commands().filter((a) => a.type === "close")).toHaveLength(1);
});
it("unavailable native windows and unsupported handshakes retain the text fallback", async () => {
  const f = setup();
  f.open.mockRejectedValueOnce(new Error("unsupported"));
  f.start();
  await flush();
  expect(f.state.phase).toBe("failed");
  const other = setup();
  other.start();
  await flush();
  await other.send(notify("ui/notifications/sandbox-proxy-ready"));
  await other.send(invoke(1, "ui/initialize", { ...init, protocolVersion: "unsupported" }));
  expect(other.state.phase).toBe("failed");
  expect(other.messages.some((m) => m.method === "ui/notifications/tool-input")).toBe(false);
});
it("a closed window invalidates an open prompt and an unknown approval result is never replayed", async () => {
  const f = setup();
  await f.ready();
  await f.send(call);
  f.ask.mockRejectedValueOnce(new Error("view_unavailable"));
  f.host.decide(f.state.prompt!, true);
  await flush();
  expect(f.state.uncertain).toBe(true);
  expect(f.commands().filter((c) => c.type === "approve")).toHaveLength(1);
  f.windowGone();
  await flush();
  expect(f.state.prompt).toBeUndefined();
});

it("leaving the inspector requests teardown once and revokes queued writes", async () => {
  const f = setup();
  await f.ready();
  await f.send(call);
  const before = f.state.prompt!;
  f.host.dispose();
  f.host.dispose();
  f.host.decide(before, true);
  await flush();
  expect(f.messages.filter((m) => m.method === "ui/resource-teardown")).toHaveLength(1);
  expect(f.commands().filter((c) => c.type === "approve")).toHaveLength(0);
  await vi.advanceTimersByTimeAsync(1250);
  expect(f.actions.at(-1)).toEqual({ type: "close" });
});

it("allows a slow native start but enforces a separate view handshake deadline", async () => {
  const f = setup();
  f.start();
  await flush();
  await vi.advanceTimersByTimeAsync(27000);
  expect(f.actions).not.toContainEqual({ type: "close" });
  await f.send(notify("ui/notifications/sandbox-proxy-ready"));
  expect(f.messages[0]?.method).toBe("ui/notifications/sandbox-resource-ready");
  await vi.advanceTimersByTimeAsync(21000);
  expect(f.state.phase).toBe("failed");
  expect(f.actions.at(-1)).toEqual({ type: "close" });
});
