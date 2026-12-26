// @vitest-environment node
import { EventEmitter } from "node:events";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import plugin, { asV1, newState, toDevboxEvent } from "../../../../../crates/agents/assets/opencode-plugin";

const spawn = vi.hoisted(() => vi.fn());
vi.mock("node:child_process", () => ({ spawn, default: { spawn } }));

const RECORDING = "../../../../../crates/agents/tests/fixtures/opencode-2.6.3/events.jsonl";
const ENV = ["DEVBOX_AGENT_ID", "DEVBOX_AGENT_LAUNCH", "DEVBOX_BIN"] as const;
let saved: Record<string, string | undefined> = {};
beforeEach(() => {
  saved = Object.fromEntries(ENV.map((key) => [key, process.env[key]]));
  spawn.mockReset();
  // A new opencode process.
  delete (globalThis as { [key: symbol]: unknown })[Symbol.for("devbox.opencode")];
});
afterEach(() => {
  for (const key of ENV) {
    if (saved[key] === undefined) delete process.env[key];
    else process.env[key] = saved[key];
  }
});

/** The reports of each `# run N:` and `# case N:` of the recording. A run is a new opencode process,
 * so it starts with nothing kept; a case goes on in the process of the run before it. */
function recordedReports() {
  const cases: { name: string; reports: unknown[] }[] = [];
  let state = newState();
  for (const line of readFileSync(fileURLToPath(new URL(RECORDING, import.meta.url)), "utf8").split("\n")) {
    const header = /^# (run|case) \d+: (.+)$/.exec(line);
    if (header) {
      if (header[1] === "run") state = newState();
      cases.push({ name: header[2] ?? "", reports: [] });
    } else if (line.trim() && !line.startsWith("#")) {
      const report = toDevboxEvent(asV1(JSON.parse(line)), state);
      if (report) cases.at(-1)?.reports.push(report);
    }
  }
  return cases;
}

const working = { v: 1, event: "working", sessionId: "ses_d5b271551ffegKwIcIg9dWjawS" };
const idle = { v: 1, event: "idle" };
const resolved = { v: 1, event: "inputResolved" };
const shell = { v: 1, event: "needsInput", kind: "permission", message: "shell" };
const which = { v: 1, event: "needsInput", kind: "question", message: "Which one?" };

test("recorded opencode 2 events become devbox reports in order", () => {
  expect(recordedReports()).toEqual([
    { name: "a turn", reports: [working, idle] },
    { name: "a command allowed once", reports: [working, shell, resolved, idle] },
    { name: "a command closed with esc", reports: [working, shell, resolved, idle] },
    { name: "a question answered", reports: [working, which, resolved, idle] },
    { name: "a question closed with esc", reports: [working, which, resolved, idle] },
    {
      name: "a subagent whose command is asked for after the turn",
      reports: [working, idle, shell, resolved, working, idle],
    },
    { name: "a turn stopped with esc esc", reports: [working, idle] },
    { name: "a turn the provider refused", reports: [working, idle] },
    { name: "the same conversation in a new process (-s <id>)", reports: [working, idle] },
  ]);
});

type Shell = { env: Record<string, string> };

/** opencode 2's context: the events it streams, and the hook it lets the plugin register. */
function context(events: unknown[], before = async (_index: number) => {}) {
  let finish = () => {};
  const done = new Promise<void>((resolve) => {
    finish = resolve;
  });
  const hooks: ((input: Shell) => void)[] = [];
  const subscribed: string[][] = [];
  return {
    hooks,
    subscribed,
    done,
    ctx: {
      event: {
        subscribe: ({ types }: { types: string[] }) => {
          subscribed.push(types);
          return (async function* () {
            for (const [index, event] of events.entries()) {
              await before(index);
              yield event;
            }
            finish();
          })();
        },
      },
      shell: {
        // A registration that never ends, as 2.6.3's does while `setup` still runs.
        hook: (_name: "create.before", change: (input: Shell) => void) => {
          hooks.push(change);
          return new Promise<never>(() => {});
        },
      },
    },
  };
}

/** Gives this process a task whose reports end at once. */
function inTask() {
  Object.assign(process.env, { DEVBOX_BIN: "/owned/devbox", DEVBOX_AGENT_ID: "a1", DEVBOX_AGENT_LAUNCH: "l1" });
  spawn.mockImplementation(() => {
    const child = Object.assign(new EventEmitter(), { unref: vi.fn() });
    queueMicrotask(() => child.emit("exit", 0));
    return child;
  });
}
const at = (type: string) => ({ type, data: { sessionID: "ses_1" } });
const reported = () => spawn.mock.calls.map((call) => call[1]?.[4]);
const turn = [JSON.stringify({ v: 1, event: "working", sessionId: "ses_1" }), JSON.stringify(idle)];

test("setup reports the events of opencode 2 and empties the task's names for its commands", async () => {
  inTask();
  const { ctx, hooks, subscribed } = context([at("session.execution.started"), at("session.execution.succeeded")]);
  // Returns although the hook's registration never does.
  await plugin.setup(ctx);
  expect(process.env.DEVBOX_AGENT_ID).toBeUndefined();
  expect(subscribed[0]).toContain("form.cancelled");
  const input = { env: { DEVBOX_AGENT_ID: "a1", DEVBOX_AGENT_LAUNCH: "l1", OTHER: "kept" } };
  for (const hook of hooks) hook(input);
  expect(input.env).toEqual({ DEVBOX_AGENT_ID: "", DEVBOX_AGENT_LAUNCH: "", OTHER: "kept" });
  await vi.waitFor(() => expect(spawn).toHaveBeenCalledTimes(2));
  expect(reported()).toEqual(turn);
});

/** The plugin as `/reload` imports it again: a new copy of the module in the same process. */
async function reload(): Promise<typeof plugin> {
  vi.resetModules();
  return (await import("../../../../../crates/agents/assets/opencode-plugin")).default;
}

test("a reload in the middle of a turn keeps the task, its state and the commands' empty names", async () => {
  inTask();
  await (await reload()).setup(context([at("session.execution.started")]).ctx);
  // The id has left the environment: only what the process kept says which task this is.
  expect(process.env.DEVBOX_AGENT_ID).toBeUndefined();
  const after = context([at("session.execution.succeeded")]);
  await (await reload()).setup(after.ctx);
  const input = { env: { DEVBOX_AGENT_ID: "a1", DEVBOX_AGENT_LAUNCH: "l1" } };
  for (const hook of after.hooks) hook(input);
  expect(input.env).toEqual({ DEVBOX_AGENT_ID: "", DEVBOX_AGENT_LAUNCH: "" });
  await vi.waitFor(() => expect(reported()).toEqual(turn));
});

test("two copies of the plugin that hear the same events report each state once", async () => {
  inTask();
  const events = [at("session.execution.started"), at("session.execution.succeeded")];
  // Each listener must finish the preceding event before either sees the next one.
  const waiting = new Map<number, () => void>();
  const barrier = (index: number) =>
    new Promise<void>((resolve) => {
      const release = waiting.get(index);
      if (release) {
        release();
        resolve();
      } else waiting.set(index, resolve);
    });
  const first = context(events, barrier);
  const second = context(events, barrier);
  await (await reload()).setup(first.ctx);
  await (await reload()).setup(second.ctx);
  await Promise.all([first.done, second.done]);
  const store = (globalThis as { [key: symbol]: { queue: Promise<void> } })[Symbol.for("devbox.opencode")];
  await store?.queue;
  expect(reported()).toEqual(turn);
});

test("a child can ask before the root finishes and keep waiting", () => {
  const state = newState();
  const record = readFileSync(fileURLToPath(new URL(RECORDING, import.meta.url)), "utf8");
  const events =
    record
      .split("# case 6:")[1]
      ?.split("\n")
      .slice(1, 12)
      .map((line) => JSON.parse(line)) ?? [];
  const hear = (index: number) => toDevboxEvent(asV1(events[index]), state);
  expect(hear(0)).toEqual(working);
  hear(1);
  hear(3);
  expect(hear(6)).toEqual(shell);
  expect(hear(5)).toEqual(shell);
  expect(hear(7)).toEqual(resolved);
  expect(hear(10)).toBeUndefined();
});
