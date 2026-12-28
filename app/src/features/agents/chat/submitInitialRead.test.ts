import { RpcError } from "../../../rpc/client";
import { ProjectWire } from "../../projects/test-wire";
import { DRAFT_KEY } from "../detail/draftStorage";
import { draftOf, useDrafts } from "../detail/drafts";
import { conversation } from "../test-fixtures";
import { feedOf } from "./feed";
import { stopAndSend } from "./stopAndSend";
import { forgetWindow, outgoing, post, returns } from "./submission";
import { SUBMISSIONS_KEY } from "./submitAttempts";
import { textHash, watchStop } from "./submitBook";

const task = "delayed";
const feed = { id: task, missed: vi.fn() };

beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.getState().set(task, "이전 지시");
});

function unreadableOnce(key: string) {
  const get = Storage.prototype.getItem;
  const fault = vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
    if (name !== key) return get.call(this, name);
    fault.mockRestore();
    throw new Error("temporarily unreadable");
  });
}

test.each([
  [SUBMISSIONS_KEY, false],
  [DRAFT_KEY, false],
  [SUBMISSIONS_KEY, true],
  [DRAFT_KEY, true],
] as const)(
  "an old press waiting for the lock cannot bring back an accepted instruction on a failed %s read (interrupt %s)",
  async (key, stopped) => {
    const before = outgoing(task);
    const stop = stopped ? watchStop(task, before.stamp, textHash(before.text)) : undefined;
    if (stopped) expect(stop).toBeDefined();
    const done = await post(feed, before, "queue", async ({ requestId, content }) => ({
      id: requestId,
      content,
      state: "queued",
      reason: null,
      atMs: 1,
      version: 1,
    }));
    expect(done).toEqual({ how: "queue" });
    expect(draftOf(task).text).toBe("");
    unreadableOnce(key);
    const again = vi.fn();
    expect(await post(feed, before, "queue", again, stop)).toMatchObject({ notice: { why: "storage" } });
    expect(again).not.toHaveBeenCalled();
    expect(draftOf(task).text).toBe("");
    expect(returns(task)).toEqual([]);
  },
);

test.each([SUBMISSIONS_KEY, DRAFT_KEY])(
  "a held interrupt still keeps the unsent words on a transient %s failure",
  async (key) => {
    const before = outgoing(task);
    const stop = watchStop(task, before.stamp, textHash(before.text))!;
    useDrafts.getState().set(task, "다른 글");
    unreadableOnce(key);
    const submit = vi.fn();
    const result = await post(feed, before, "send", submit, stop);
    expect(result).toMatchObject({ notice: { why: "storage" } });
    expect(submit).not.toHaveBeenCalled();
    expect(draftOf(task).text).toBe("다른 글\n\n이전 지시");
  },
);

test.each([SUBMISSIONS_KEY, DRAFT_KEY, "write"])(
  "a held interrupt keeps an older unresolved call separate on a transient %s failure",
  async (key) => {
    const before = outgoing(task);
    const unknown = await post(feed, before, "queue", async () => {
      throw new RpcError("connection_lost");
    });
    const stop = watchStop(task, before.stamp, textHash(before.text))!;
    expect(stop.pending).toBeDefined();
    expect(unknown).toMatchObject({ notice: { requestId: stop.pending } });
    useDrafts.getState().set(task, "다른 글");
    if (key === "write") {
      const set = Storage.prototype.setItem;
      vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
        if (name === SUBMISSIONS_KEY) throw new Error("quota");
        set.call(this, name, value);
      });
    } else unreadableOnce(key);
    const submit = vi.fn();
    const result = await post(feed, before, "send", submit, stop);
    expect(result).toMatchObject({ notice: { why: "storage" } });
    expect(submit).not.toHaveBeenCalled();
    expect(draftOf(task).text).toBe("다른 글");
    expect(returns(task)).toMatchObject([{ instruction: stop.pending, text: "이전 지시" }]);
  },
);

test("a refused first interrupt keeps its original text if checking its marker fails once", async () => {
  const wire = new ProjectWire();
  const held = feedOf(wire.client, task);
  held.accept(conversation(task, { turn: { id: "turn", by: "user", startedMs: 1 } }));
  vi.spyOn(wire.client, "call").mockImplementation(async (method) => {
    if (method === "agents.interrupt") {
      useDrafts.getState().set(task, "다른 글");
      unreadableOnce(SUBMISSIONS_KEY);
    }
    throw new RpcError("internal");
  });
  await stopAndSend(wire.client, held, "turn");
  expect(draftOf(task).text).toBe("다른 글\n\n이전 지시");
  expect(JSON.parse(localStorage.getItem(SUBMISSIONS_KEY)!).stops).toEqual([]);
});
