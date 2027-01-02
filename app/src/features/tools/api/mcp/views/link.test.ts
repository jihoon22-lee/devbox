import type { McpInput, McpViewEvent } from "../../../../../rpc/gen/rpc";
import { applyMcp, initialMcp } from "../session";
import { ViewLink } from "./link";

function fixture() {
  let next = 0;
  const sent: McpInput[] = [];
  const link = new ViewLink(
    () => String(++next),
    (m) => {
      sent.push(m);
    },
  );
  const answer = (id: string, event: McpViewEvent) => link.consume({ id, type: "view", event });
  return { link, sent, answer };
}
const view = "test-window";
const source = { resultId: "m2", uri: "ui://summary" };
const opened = {
  type: "opened" as const,
  view,
  tool: "render",
  uri: source.uri,
  inputJson: "{}",
  resultJson: "{}",
  html: "OK",
};

test("only inspector calls with the listed resource URI are eligible, never a prompt using the same name", () => {
  const state = {
    ...initialMcp(),
    status: "ready" as const,
    pending: { m1: { kind: "list" as const, what: "tools" as const } },
  };
  const result = applyMcp(state, {
    type: "result",
    id: "m1",
    json: JSON.stringify({
      tools: [
        { name: "render", _meta: { ui: { resourceUri: source.uri } } },
        { name: "older", _meta: { "ui/resourceUri": "ui://legacy" } },
        { name: "bad", _meta: { ui: { resourceUri: "https://example.invalid/" } } },
      ],
    }),
  });
  expect(result.tools.map((t) => t.viewUri)).toEqual([source.uri, "ui://legacy", undefined]);
  const pending = {
    m2: { kind: "call" as const, label: "render", viewUri: source.uri },
    m3: { kind: "call" as const, label: "render" },
  };
  const done = applyMcp(
    applyMcp({ ...result, pending }, { type: "result", id: "m2", json: JSON.stringify({ content: [] }) }),
    { type: "result", id: "m3", json: "{}" },
  );
  const failed = applyMcp(
    { ...result, pending },
    { type: "result", id: "m2", json: JSON.stringify({ isError: true, content: [] }) },
  );
  expect(failed.results[0]?.viewUri).toBeUndefined();
  expect(failed.results[0]?.json).toContain("isError");
  expect(done.results.map((t) => t.viewUri)).toEqual([undefined, source.uri]);
  expect(JSON.stringify(applyMcp(done, { type: "view", id: "wrong", event: opened }))).toEqual(JSON.stringify(done));
});

test("view control replies never become inspector results; unknown identities and ordinary IDs cannot settle them", async () => {
  const { link, answer, sent } = fixture();
  const fresh = link.ask({ type: "open", ...source });
  expect(link.consume({ type: "result", id: "m1", json: "{}" })).toBe(false);
  expect(answer("other", opened)).toBe(true);
  expect(answer("1", opened)).toBe(true);
  await expect(fresh).resolves.toEqual(opened);
  const read = link.ask({ type: "read", view, uri: "ui://data" });
  expect(answer("2", { type: "result", view: "different", json: "{}" })).toBe(true);
  await expect(read).rejects.toThrow("view_stale");
  expect(sent[0]).toEqual({ type: "view", id: "1", action: { type: "open", ...source } });
});

test("cancellation and disconnect settle once and never repeat a possibly accepted write", async () => {
  const { link, sent, answer } = fixture();
  const lost = vi.fn();
  const release = link.listen(lost);
  const controller = new AbortController();
  const r = link.ask({ type: "approve", view, name: "run", expect: "K", argumentsJson: "{}" }, controller.signal);
  controller.abort();
  expect(sent[1]).toEqual({ type: "cancel", id: "1" });
  await expect(r).rejects.toThrow("cancelled");
  answer("1", { type: "result", view, json: "{}" });
  const pending = link.ask({ type: "prepare", view, name: "run", argumentsJson: "{}" });
  link.end();
  link.end();
  await expect(pending).rejects.toThrow("view_session");
  expect(lost).toHaveBeenCalledTimes(1);
  release();
  await expect(link.ask({ type: "open", ...source })).rejects.toThrow("view_session");
  expect(sent).toHaveLength(3);
});

test("an inspector and a view share pending tool identities, not their display labels", async () => {
  const { noteViewCall, busy } = await import("../session");
  const ready = { ...initialMcp(), status: "ready" as const };
  const pending = { kind: "call" as const, label: "save" };
  const approve: McpInput = {
    type: "view",
    id: "m9",
    action: { type: "approve", view, name: "save", expect: "valid-once", argumentsJson: "{}" },
  };
  expect(noteViewCall({ ...ready, pending: { m1: pending } }, approve)).toBeNull();
  const active = noteViewCall(ready, approve)!;
  expect(busy(active, pending)).toBe(true);
  expect(busy(active, { ...pending, label: "other" })).toBe(false);
  const done = applyMcp(active, { type: "view", id: "m9", event: { type: "result", view, json: "{}" } });
  expect(busy(done, pending)).toBe(false);
});

test("a local busy refusal discards only its request and leaves the connection available", async () => {
  let index = 0;
  const link = new ViewLink(
    () => String(++index),
    (input) => {
      if (input.id === "1") throw new Error("view_busy");
    },
  );
  await expect(link.ask({ type: "prepare", view, name: "save", argumentsJson: "{}" })).rejects.toThrow("view_busy");
  const next = link.ask({ type: "read", view, uri: source.uri });
  expect(link.consume({ type: "view", id: "2", event: { type: "result", view, json: "{}" } })).toBe(true);
  await expect(next).resolves.toMatchObject({ type: "result", view, json: "{}" });
});

test("only an approved app call leaves a bounded non-sensitive pending record on disconnect", async () => {
  const { noteViewCall, leaveMcp } = await import("../session");
  const ready = {
    ...initialMcp(),
    status: "ready" as const,
    server: { name: "Windows", version: "1", protocol: "2026-07-28" },
  };
  const approved = noteViewCall(ready, {
    type: "view",
    id: "m9",
    action: { type: "approve", view, name: "save", expect: "hidden-key", argumentsJson: '{"secret":"never copy"}' },
  })!;
  expect(approved.pending.m9).toMatchObject({ kind: "call", label: "MCP 앱 · save", view });
  const next = initialMcp(leaveMcp(approved));
  expect(next.interrupted[0]).toContain("m9");
  expect(next.interrupted[0]).toContain("save");
  expect(JSON.stringify(approved)).not.toMatch(/hidden-key|never copy/);
  expect(
    applyMcp(approved, { type: "view", id: "m9", event: { type: "result", view, json: "{}" } }).results[0],
  ).toMatchObject({ id: "m9", json: "{}" });
  expect(
    applyMcp(approved, { type: "view", id: "m9", event: { type: "result", view: "elsewhere", json: "{}" } }).results[0]
      ?.uncertain,
  ).toBe(true);
});
