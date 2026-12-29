import { RpcError } from "../../../rpc/client";
import { useDrafts } from "../detail/drafts";
import { ReturnStorage, takeBack } from "./queueReturns";
import { forgetWindow, outAs, outgoing, post, returned, returning, returns, settled, submission } from "./submission";
import { SUBMISSIONS_KEY as key } from "./submitAttempts";
import { textHash } from "./submitBook";

const sent = {
  task: "peer",
  requestId: "old",
  hash: textHash("처음"),
  how: "queue",
  unresolved: 1,
  copy: { text: "처음" },
};
const back = { task: "peer", instruction: "withdrawn", text: "보관", owner: "first" };
const later = { ...back, owner: "later" };
const saved = () => JSON.parse(localStorage.getItem(key)!);
const feed = { id: "here", missed: vi.fn() };
const item = {
  id: "i",
  content: { type: "text", text: "예약" },
  atMs: 1,
  version: 1,
  state: "refused",
  reason: null,
} as const;

beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, stamps: {} });
  localStorage.setItem(key, JSON.stringify({ sent: [sent], back: [back] }));
});

function failWriting(at = 1) {
  const set = Storage.prototype.setItem;
  let writes = 0;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
    if (name === key && ++writes === at) throw new Error("quota");
    set.call(this, name, value);
  });
}

function failReading(at: number) {
  const get = Storage.prototype.getItem;
  let reads = 0;
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
    if (name === key && ++reads === at) throw new Error("read");
    return get.call(this, name);
  });
}

test("a failed save cannot put back another window's settled number or withdrawn copy", () => {
  failWriting();
  returning("here", "local", "내 글");
  localStorage.setItem(key, JSON.stringify({ sent: [], back: [] }));
  expect(returns("here")).toMatchObject([{ instruction: "local" }]);
  submission("here", "다음", "queue");
  forgetWindow();
  expect(returns("peer")).toEqual([]);
  expect(outAs("peer", "처음")).toBeUndefined();
  expect(returns("here")).toMatchObject([{ instruction: "local" }]);
});

test("consecutive failed saves keep only local changes and exact removals", () => {
  const full = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  returning("here", "local", "내 글");
  returning("here", "second", "다음 글");
  returned("peer", "withdrawn", back);
  returned("peer", "old");
  full.mockRestore();
  expect(returns("peer")).toEqual([]);
  expect(outAs("peer", "처음")).toBe("old");
  localStorage.setItem(key, JSON.stringify({ sent: [], back: [later] }));
  submission("here", "더하기", "queue");
  forgetWindow();
  expect(returns("here")).toHaveLength(2);
  expect(returns("peer")).toMatchObject([{ owner: "later" }]);
  expect(outAs("peer", "처음")).toBeUndefined();
});

test("an unsaved change of a local recovery survives until it can be published", () => {
  returning("here", "i", "처음");
  failWriting();
  returning("here", "i", "고쳤습니다");
  expect(returns("here")).toMatchObject([{ instruction: "i", text: "고쳤습니다" }]);
  settled("old");
  forgetWindow();
  expect(returns("here")).toMatchObject([{ instruction: "i", text: "고쳤습니다" }]);
});

test("a later withdrawal wins over a failed local change", () => {
  returning("here", "i", "처음");
  failWriting();
  returning("here", "i", "고쳤습니다");
  localStorage.setItem(key, JSON.stringify({ sent: [], back: [{ ...later, task: "here", instruction: "i" }] }));
  returning("other", "j", "다른 글");
  forgetWindow();
  expect(returns("here")).toMatchObject([{ owner: "later", text: "보관" }]);
});

test.each([1, 2, 3])("a successful reply settles both receipt and copy despite a failure at read %i", async (at) => {
  useDrafts.getState().set("here", "신청");
  const result = await post(feed, outgoing("here"), "queue", async ({ requestId, content }) => {
    returning("here", requestId, "신청");
    failReading(at);
    return { ...item, id: requestId, content, state: "queued" };
  });
  vi.restoreAllMocks();
  if (at === 1) {
    expect(result).toMatchObject({ notice: { why: "uncertain" } });
    expect(useDrafts.getState().text.here).toBe("신청");
    expect(outAs("here", "신청")).toBeDefined();
  } else {
    expect(result).toEqual({ how: "queue" });
    expect(saved()).toEqual({ sent: [sent], back: [back] });
  }
});

test("a failed receipt cleanup after a successful RPC does not claim to have saved the answer", async () => {
  useDrafts.getState().set("here", "신청");
  const result = await post(feed, outgoing("here"), "queue", async ({ requestId, content }) => {
    failWriting();
    return { ...item, id: requestId, content, state: "queued" };
  });
  expect(result).toMatchObject({ notice: { why: "uncertain" } });
  expect(saved().sent).toHaveLength(2);
});

test("a restored draft consumes the same recovery row it read, without a fourth read", async () => {
  failReading(4);
  await takeBack("here", item, async () => {});
  vi.restoreAllMocks();
  expect(useDrafts.getState().text.here).toBe("예약");
  expect(saved()).toEqual({ sent: [sent], back: [back] });
});

test("a failed recovery cleanup never reports success", async () => {
  failWriting(2);
  await expect(takeBack("here", item, async () => {})).rejects.toBeInstanceOf(ReturnStorage);
  expect(useDrafts.getState().text.here).toBe("예약");
  expect(saved().back).toHaveLength(2);
});

test("a late command cannot replace an unanswered plain text submission after a failed read", async () => {
  const text = "/review a";
  useDrafts.getState().write("here", text, { origin: "typed" });
  const original = await post(feed, outgoing("here"), "queue", async () => {
    throw new RpcError("connection_lost");
  });
  const id = outAs("here", text);
  expect(original).toMatchObject({ notice: { requestId: id } });
  forgetWindow();
  useDrafts.getState().write("here", text, { origin: "typed", name: "review", late: true });
  failReading(1);
  const stale = outgoing("here");
  expect(stale.content.type).toBe("command");
  const rpc = vi.fn();
  expect(await post(feed, stale, "queue", rpc)).toMatchObject({ notice: { why: "uncertain", requestId: id } });
  expect(rpc).not.toHaveBeenCalled();
  expect(outgoing("here").content).toEqual({ type: "text", text });
  expect(outAs("here", text)).toBe(id);
});

test.each(["withdrawn", "accepted"] as const)(
  "an earlier %s reply keeps a retry beside newer text even if saving its answer fails",
  async (state) => {
    const text = "확인할 글";
    const draft = (value: string) => useDrafts.getState().set("here", value);
    draft(text);
    await post(feed, outgoing("here"), "queue", async () => {
      throw new RpcError("connection_lost");
    });
    const id = outAs("here", text);
    draft("다른 지시");
    draft(text);
    const result = await post(feed, outgoing("here"), "queue", async ({ requestId, content }) => {
      expect(requestId).toBe(id);
      draft("다시 쓴 글");
      failWriting();
      return { ...item, id: requestId, content, state };
    });
    expect(useDrafts.getState().text.here).toBe("다시 쓴 글\n\n확인할 글");
    expect(result).toMatchObject({ notice: { why: state === "withdrawn" ? "withdrawn" : "repeated", kept: "behind" } });
    expect(saved().back).toContainEqual(back);
    expect(saved().sent).toContainEqual(sent);
  },
);
