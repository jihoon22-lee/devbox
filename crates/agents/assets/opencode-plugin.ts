// devbox opencode plugin. devbox writes this file as the `index.ts` of a folder of its own and loads
// it only in its own tasks, through OPENCODE_CONFIG_CONTENT, next to the user's own plugins:
// opencode 1 calls `server()`, opencode 2 (which reads no plugin file) calls `setup()`. It reports the task's session to
// devbox with `devbox agent event --from opencode <report>`, imports nothing but
// node:child_process, and never throws into opencode. It takes the task id and launch id out of
// opencode's environment, so a child that opencode starts with a copy of that environment gets no
// task id, and a nested opencode among them stays inert. S7-14 H3 observes this in the real tool.
import { spawn } from "node:child_process";

/** One report: the last argument of `devbox agent event --from opencode`. */
export type DevboxPayload = {
  v: 1;
  event: "working" | "idle" | "needsInput" | "inputResolved";
  /** What a `needsInput` waits on. */
  kind?: InputKind;
  sessionId?: string;
  message?: string;
};

/** A permission prompt or a question dialog: either stops the task until the user answers. */
type InputKind = "permission" | "question";

/** An open request: the session that asked, and what its wait shows. */
type Request = { session: string; kind: InputKind; message?: string };

/** What the plugin remembers about the sessions of one opencode process. */
export type PluginState = {
  /** Sessions without a parent. */
  roots: Set<string>;
  /** Sessions with a parent: subagents, whose turns are not the task's. */
  parents: Map<string, string | undefined>;
  /** Root sessions reported as working. */
  busy: Set<string>;
  /** Open permission and question requests by kind and id, in the order they were asked. */
  pending: Map<string, Request>;
};

type Fields = Record<string, unknown>;

/** How long one report may take before the next is sent anyway. `devbox` gives up after 3 s. */
const REPORT_WAIT_MS = 5000;
/** How many code points of a request's text a report carries. */
const MESSAGE_CODE_POINTS = 200;

export function newState(): PluginState {
  return { roots: new Set(), parents: new Map(), busy: new Set(), pending: new Map() };
}

function fields(value: unknown): Fields | undefined {
  return typeof value === "object" && value !== null ? (value as Fields) : undefined;
}

function text(value: unknown): string | undefined {
  return typeof value === "string" && value !== "" ? value : undefined;
}

/** A request's text, cut between code points: half an emoji would make the report unreadable. */
function cut(message: string): string {
  return Array.from(message).slice(0, MESSAGE_CODE_POINTS).join("");
}

/** The wait a request shows: its kind, and its text when it has any. */
function waiting({ kind, message }: Request): DevboxPayload {
  return message ? { v: 1, event: "needsInput", kind, message } : { v: 1, event: "needsInput", kind };
}

/** A request that waits for the user, from any session: a subagent's stops the task as well. */
function asked(state: PluginState, kind: InputKind, properties: Fields, message?: string): DevboxPayload | undefined {
  const id = text(properties.id);
  const session = text(properties.sessionID);
  if (!id || !session || state.pending.has(`${kind}:${id}`)) return undefined;
  const request: Request = message ? { session, kind, message: cut(message) } : { session, kind };
  state.pending.set(`${kind}:${id}`, request);
  return waiting(request);
}

/** A request answered: the task goes on once none is left open. Until then the wait shows the
 * latest request still open, so its text is never one already answered. */
function answered(state: PluginState, kind: InputKind, properties: Fields): DevboxPayload | undefined {
  const id = text(properties.requestID);
  if (!id || !state.pending.delete(`${kind}:${id}`)) return undefined;
  return nextWait(state);
}

function nextWait(state: PluginState): DevboxPayload {
  const latest = [...state.pending.values()].pop();
  return latest ? waiting(latest) : { v: 1, event: "inputResolved" };
}

/** A cancelled turn may never send a reply or an idle event for its children. */
function belongsTo(state: PluginState, session: string, ancestor: string): boolean {
  // Bound the walk even if the tool emits a cyclic parent chain.
  let current: string | undefined = session;
  for (let n = 0; current && n <= state.parents.size; n++) {
    if (current === ancestor) return true;
    const parent = state.parents.get(current);
    // With multiple roots, an unannounced child could belong to any active turn.
    if (!parent) return state.parents.has(current) && state.busy.size === 0;
    current = parent;
  }
  return false;
}

/** The report one opencode event makes, if any. */
export function toDevboxEvent(event: unknown, state: PluginState): DevboxPayload | undefined {
  const properties = fields(fields(event)?.properties);
  if (!properties) return undefined;
  switch (fields(event)?.type) {
    case "session.created":
    case "session.updated": {
      const info = fields(properties.info);
      const id = text(info?.id);
      if (!id) return undefined;
      const parent = text(info?.parentID);
      if (parent) {
        // A session taken for a root until its parent was known: its turns were never the task's.
        state.parents.set(id, parent);
        state.roots.delete(id);
        state.busy.delete(id);
      } else if (!state.parents.has(id)) {
        state.roots.add(id);
      }
      return undefined;
    }
    case "session.status": {
      const session = text(properties.sessionID);
      const status = text(fields(properties.status)?.type);
      if (!session || !status) return undefined;
      if (status === "busy" || status === "retry") {
        if (state.parents.has(session) || state.busy.has(session)) return undefined;
        // A session never announced that starts while a root works is that root's subagent.
        if (!state.roots.has(session) && state.busy.size > 0) {
          state.parents.set(session, state.busy.size === 1 ? state.busy.values().next().value : undefined);
          return undefined;
        }
        state.busy.add(session);
        return { v: 1, event: "working", sessionId: session };
      }
      if (status !== "idle") return undefined;
      // A session that stops drops its open requests without answering them.
      const ended = state.busy.delete(session);
      let dropped = false;
      for (const [key, request] of state.pending) {
        // v2 children run independently, even after their parent's execution ends.
        if (properties.independent ? request.session === session : belongsTo(state, request.session, session)) {
          state.pending.delete(key);
          dropped = true;
        }
      }
      if (ended) {
        return state.pending.size ? nextWait(state) : { v: 1, event: "idle" };
      }
      return dropped ? nextWait(state) : undefined;
    }
    case "permission.asked":
      // The permission's name only: its patterns can hold a command line or a path.
      return asked(state, "permission", properties, text(properties.permission));
    case "permission.replied":
      return answered(state, "permission", properties);
    case "question.asked": {
      const questions = Array.isArray(properties.questions) ? properties.questions : [];
      return asked(state, "question", properties, text(fields(questions[0])?.question));
    }
    case "question.replied":
    case "question.rejected":
      return answered(state, "question", properties);
    default:
      return undefined;
  }
}

type DevboxHooks = { event?: (input: { event: unknown }) => Promise<void> };

/** The task an opencode process reports for, and the launch its reports are bound to. */
type Task = { bin: string; id: string; launch?: string };

/** What an opencode process keeps across the copies of this module: opencode 2 imports a new one
 * on `/reload` and when its plugins change, when the environment no longer has the task. */
type Kept = { task?: Task; state: PluginState; queue: Promise<void> };
const KEPT: unique symbol = Symbol.for("devbox.opencode") as never;

function kept(): Kept {
  const global = globalThis as { [KEPT]?: Kept };
  global[KEPT] ??= { state: newState(), queue: Promise.resolve() };
  return global[KEPT];
}

/** The task to report for. Its id and launch are deleted from the environment, so a child that
 * opencode starts with a copy of it (`{ ...process.env }`) gets no task id, and a nested
 * `opencode run` loads this plugin with no task and stays inert instead of reporting its sessions
 * as the task's. Under Bun Workers a direct read of `process.env` and a spawn without an `env`
 * option may still see them. The reports carry the id and the launch instead. */
function take(env: typeof process.env): Task | undefined {
  const { DEVBOX_BIN: bin, DEVBOX_AGENT_ID: id, DEVBOX_AGENT_LAUNCH: launch } = env;
  delete env.DEVBOX_AGENT_ID;
  delete env.DEVBOX_AGENT_LAUNCH;
  const store = kept();
  if (bin && id) store.task = launch === undefined ? { bin, id } : { bin, id, launch };
  return store.task;
}

/** One report's environment: opencode's own, with the task `devbox agent event` reports for. */
function reportEnv({ id, launch }: Task): typeof process.env {
  const env = { ...process.env, DEVBOX_AGENT_ID: id };
  return launch === undefined ? env : { ...env, DEVBOX_AGENT_LAUNCH: launch };
}

/** Sends each event's report, one at a time, so devbox receives them in opencode's order. */
function reporter(task: Task): (event: unknown) => void {
  // Shared by every copy: an event two of them hear is one report.
  const store = kept();
  const report = (payload: DevboxPayload) =>
    new Promise<void>((done) => {
      try {
        const child = spawn(task.bin, ["agent", "event", "--from", "opencode", JSON.stringify(payload)], {
          stdio: "ignore",
          env: reportEnv(task),
        });
        const guard = setTimeout(done, REPORT_WAIT_MS);
        if (typeof guard === "object") guard.unref();
        const finish = () => {
          clearTimeout(guard);
          done();
        };
        child.on("error", finish);
        child.on("exit", finish);
        child.unref();
      } catch {
        done();
      }
    });
  return (event) => {
    try {
      const payload = toDevboxEvent(event, store.state);
      if (payload) store.queue = store.queue.then(() => report(payload));
    } catch {
      // Reporting is best-effort: opencode never sees an error from it.
    }
  };
}

/** An event of opencode 2 as the event of opencode 1 that says the same. */
export function asV1(event: unknown): unknown {
  const type = text(fields(event)?.type);
  const data = fields(fields(event)?.data) ?? {};
  const status = (value: string) => ({
    type: "session.status",
    properties: { sessionID: data.sessionID, status: { type: value }, independent: true },
  });
  switch (type) {
    case "session.created":
      return { type, properties: { info: { id: data.sessionID, parentID: data.parentID } } };
    case "session.execution.started":
      return status("busy");
    case "session.execution.succeeded":
    case "session.execution.failed":
    case "session.execution.interrupted":
      return status("idle");
    case "permission.asked":
      return { type, properties: { ...data, permission: data.action } };
    case "permission.replied":
      return { type, properties: data };
    case "form.created": {
      const form = fields(data.form) ?? {};
      const first = Array.isArray(form.fields) ? fields(form.fields[0]) : undefined;
      const question = text(first?.description) ?? text(first?.title);
      return {
        type: "question.asked",
        properties: { id: form.id, sessionID: form.sessionID, questions: [{ question }] },
      };
    }
    case "form.replied":
    case "form.cancelled":
      return { type: "question.replied", properties: { requestID: data.id } };
    default:
      return undefined;
  }
}

type Context = {
  event: { subscribe: (input: { types: string[] }) => AsyncIterable<unknown> };
  shell: {
    hook: (name: "create.before", change: (input: { env: Record<string, string> }) => void) => Promise<unknown>;
  };
};

const V2_TYPES = [
  "session.created",
  "session.execution.started",
  "session.execution.succeeded",
  "session.execution.failed",
  "session.execution.interrupted",
  "permission.asked",
  "permission.replied",
  "form.created",
  "form.replied",
  "form.cancelled",
];

export default {
  id: "devbox",
  /** opencode 1 */
  async server(): Promise<DevboxHooks> {
    const task = take(process.env);
    // Outside a devbox task there is nothing to report to.
    if (!task) return {};
    const send = reporter(task);
    return {
      async event({ event }) {
        send(event);
      },
    };
  },
  /** opencode 2 */
  async setup(ctx: Context): Promise<void> {
    const task = take(process.env);
    if (!task) return;
    // Commands get their environment from opencode's own copy, where the task's id still is.
    // Never awaited: opencode 2.6.3 stops at its first instruction when `setup` waits for this.
    try {
      void Promise.resolve(
        ctx.shell.hook("create.before", (input) => {
          input.env.DEVBOX_AGENT_ID = "";
          input.env.DEVBOX_AGENT_LAUNCH = "";
        }),
      ).catch(() => {});
    } catch {
      // Without the hook the reports still go: opencode never sees an error from here.
    }
    const send = reporter(task);
    void (async () => {
      try {
        for await (const event of ctx.event.subscribe({ types: V2_TYPES })) send(asV1(event));
      } catch {
        // The stream ends with opencode.
      }
    })();
  },
};
