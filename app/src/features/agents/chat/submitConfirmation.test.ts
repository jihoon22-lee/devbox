import type { QueuedInstruction } from "../../../rpc/gen/rpc";
import { contentKey } from "./content";

vi.mock("./parts/upload", () => ({ uploadTasks: () => [], dropUploads: vi.fn() }));

const task = "confirmation";
const feed = { id: task, missed: () => {} };
const draftKey = "devbox.agentDrafts";
const bookKey = "devbox.chatSubmits";
const first = "보낼 원문";
const other = "다시 작성 중";
const image = { id: "p", mime: "image/png", name: "one.png", size: 16 };
type Question = "agents.folder_trust" | "agents.work_running" | "agents.seats_full";
type Retry = () => Promise<QueuedInstruction>;

beforeEach(() => localStorage.clear());

// Share only persistent storage. Each window receives events when the test delivers them.
async function open() {
  vi.resetModules();
  const events = vi.spyOn(window, "addEventListener");
  const [drafts, send, parts, { RpcError }] = await Promise.all([
    import("../detail/drafts"),
    import("./submission"),
    import("./parts/parts"),
    import("../../../rpc/client"),
  ]);
  const storage = events.mock.calls.filter(([event]) => event === "storage");
  for (const [event, listener] of storage) window.removeEventListener(event, listener);
  events.mockRestore();
  const notify = (oldValue: string | null) => {
    const event = new StorageEvent("storage", { key: draftKey, oldValue, newValue: localStorage.getItem(draftKey) });
    for (const [, listener] of storage) if (typeof listener === "function") listener.call(window, event);
  };
  const write = (text: string) => drafts.useDrafts.getState().set(task, text);
  const accept = async (how: "send" | "queue" = "send", beforeAnswer?: () => Promise<void>) => {
    let id = "";
    const result = await send.post(feed, send.outgoing(task), how, async ({ requestId, content }) => {
      id = requestId;
      await beforeAnswer?.();
      return { id, content, state: "accepted", version: 1, atMs: 1, reason: null };
    });
    expect(result).toEqual({ how });
    return id;
  };
  const question = async (code: Question, answer: (retry: Retry) => Promise<QueuedInstruction | undefined>) => {
    let id = "";
    const stale = vi.fn<Retry>();
    const out = send.outgoing(task);
    const result = await send.post(feed, out, "send", async ({ requestId }, during) => {
      id = requestId;
      await during(async () => {
        throw new RpcError(code);
      }).catch(() => {});
      return answer(() => during(stale));
    });
    expect(stale).not.toHaveBeenCalled();
    return { id, key: contentKey(out.content), result };
  };
  return { ...drafts, ...send, ...parts, write, notify, accept, question, RpcError };
}

test("a lost lock before a question cannot authorize a second attempt against a changed draft", async () => {
  const a = await open();
  a.write(first);
  const b = await open();
  const confirm = vi.fn();
  const retry = vi.fn<Retry>();
  let number = "";
  const locks = vi.spyOn(navigator.locks, "request");
  try {
    const result = await a.post(feed, a.outgoing(task), "send", async ({ requestId }, during) => {
      number = requestId;
      try {
        return await during(async () => {
          locks.mockRejectedValueOnce(new Error("unavailable"));
          throw new a.RpcError("agents.folder_trust");
        });
      } catch (error) {
        if (!(error instanceof a.RpcError)) throw error;
        confirm();
        b.write(other);
        return during(retry);
      }
    });
    expect(retry).not.toHaveBeenCalled();
    expect(confirm).not.toHaveBeenCalled();
    expect(result).toMatchObject({ notice: { why: "storage" } });
    expect(a.outAs(task, first)).toBe(number);
    expect(await b.accept()).toBe(number);
  } finally {
    locks.mockRestore();
  }
});

test("a picture lease stops even if both locks after a question are unavailable", async () => {
  const a = await open();
  a.write(first);
  a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
  const out = a.outgoing(task);
  const keys = () => Object.keys(localStorage).filter((key) => key.startsWith("devbox.chatAttempt."));
  const locks = vi.spyOn(navigator.locks, "request");
  let number = "";
  try {
    const result = await a.post(feed, out, "send", ({ requestId }, during) =>
      during(async () => {
        number = requestId;
        expect(keys()).toHaveLength(1);
        locks.mockRejectedValue(new Error("unavailable"));
        throw new a.RpcError("agents.work_running");
      }),
    );
    expect(result).toMatchObject({ notice: { why: "uncertain", requestId: number } });
    expect(keys()).toHaveLength(0);
    expect(a.outAs(task, contentKey(out.content))).toBe(number);
    expect(a.partsOf(task).images).toEqual([image]);
    expect(a.draftOf(task).text).toBe(first);
  } finally {
    locks.mockRestore();
  }
});

test.each(["accepted", "cancelled", "lost"])(
  "a lock failure at %s cannot renew a finished picture lease",
  async (end) => {
    const a = await open();
    a.write(first);
    a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
    const out = a.outgoing(task);
    const keys = () => Object.keys(localStorage).filter((key) => key.startsWith("devbox.chatAttempt."));
    const locks = vi.spyOn(navigator.locks, "request");
    let number = "";
    try {
      const result = await a.post(feed, out, "queue", async ({ requestId, content }) => {
        number = requestId;
        expect(keys()).toHaveLength(1);
        locks.mockRejectedValue(new Error("unavailable"));
        if (end === "lost") throw new a.RpcError("connection_lost");
        if (end === "cancelled") return;
        return { id: requestId, content, state: "queued", version: 1, atMs: 1, reason: null };
      });
      if (end !== "cancelled") expect(result).toMatchObject({ notice: { why: "uncertain", requestId: number } });
    } finally {
      locks.mockRestore();
    }
    expect(keys()).toHaveLength(0);
    const reopened = await open();
    expect(reopened.outAs(task, contentKey(out.content))).toBe(number);
    expect(reopened.partsOf(task).images).toEqual([image]);
    expect(reopened.draftOf(task).text).toBe(first);
  },
);

function failRead(key: string, once: boolean) {
  const read = Storage.prototype.getItem;
  const fault = vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, requested) {
    if (requested !== key) return read.call(this, requested);
    if (once) fault.mockRestore();
    throw new Error("unavailable");
  });
}

test.each([
  ["agents.folder_trust", false, ""],
  ["agents.work_running", false, other],
  ["agents.work_running", true, ""],
  ["agents.folder_trust", true, other],
] as const)("a late %s cannot restore an accepted draft (notified %s, next %s)", async (code, notified, next) => {
  const a = await open();
  a.write(first);
  const b = await open();
  let accepted = "";
  const { id, result } = await a.question(code, async (retry) => {
    const before = localStorage.getItem(draftKey);
    accepted = await b.accept();
    if (notified) a.notify(before);
    const empty = localStorage.getItem(draftKey);
    if (next) b.write(next);
    if (notified && next) a.notify(empty);
    expect(a.draftOf(task).text).toBe(notified ? next : first);
    return retry();
  });
  expect(accepted).toBe(id);
  const reopened = await open();
  expect(reopened.draftOf(task).text).toBe(next);
  expect(reopened.stampOf(task)).toBe(b.stampOf(task));
  expect(reopened.returns(task)).toEqual([]);
  expect(reopened.outAs(task, first)).toBeUndefined();
  expect(result).toEqual({ notice: { why: "changed" } });
});

test.each([draftKey, bookKey])("a transient %s read failure cannot restore an accepted image or text", async (key) => {
  const a = await open();
  a.write(first);
  a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
  const b = await open();
  let accepted = "";
  const press = await a.question("agents.folder_trust", async (retry) => {
    accepted = await b.accept();
    failRead(key, true);
    return retry();
  });
  expect(accepted).toBe(press.id);
  expect(press.result).toMatchObject({ notice: { why: "storage" } });
  const reopened = await open();
  expect([reopened.draftOf(task).text, reopened.partsOf(task).images]).toEqual(["", []]);
  expect(reopened.returns(task)).toEqual([]);
  expect(reopened.outAs(task, press.key)).toBeUndefined();
});

test("a persistent read failure keeps only the original receipt until the next successful press", async () => {
  const a = await open();
  a.write(first);
  const { id, key, result } = await a.question("agents.work_running", async (retry) => {
    failRead(draftKey, false);
    return retry();
  });
  expect(result).toMatchObject({ notice: { why: "storage", kept: "listed" } });
  expect(a.returns(task)).toEqual([{ instruction: id, text: first }]);
  vi.restoreAllMocks();
  const reopened = await open();
  expect(reopened.draftOf(task).text).toBe(first);
  expect(reopened.outAs(task, key)).toBe(id);
  expect(reopened.returns(task)).toEqual([]);
  expect(await reopened.accept()).toBe(id);
  const sent = await open();
  expect(sent.returns(task)).toEqual([]);
  expect(sent.outAs(task, key)).toBeUndefined();
  expect(sent.draftOf(task).text).toBe("");
});

test("a peer's change of mode can settle before the blocked confirmation handles its error", async () => {
  const a = await open();
  a.write(first);
  const b = await open();
  const { result } = await a.question("agents.folder_trust", async (retry) => {
    let blocked: unknown;
    await b.accept("queue", async () => {
      await retry().catch((error) => {
        blocked = error;
      });
    });
    throw blocked;
  });
  expect(result).toEqual({ notice: { why: "checking" } });
  const reopened = await open();
  expect(reopened.returns(task)).toEqual([]);
  expect(reopened.draftOf(task).text).toBe("");
});

test.each([true, false])("closing a seats dialog keeps only unsent words (peer accepted %s)", async (accepted) => {
  const a = await open();
  a.write(first);
  const b = await open();
  const { id, result } = await a.question("agents.seats_full", async () => {
    if (accepted) await b.accept();
    b.write(other);
    return undefined;
  });
  expect(result).toBeUndefined();
  const reopened = await open();
  expect(reopened.draftOf(task).text).toBe(accepted ? other : other + "\n\n" + first);
  expect(reopened.returns(task)).toEqual([]);
  expect(reopened.outAs(task, first)).toBe(accepted ? undefined : id);
});
