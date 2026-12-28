import { RpcError } from "../../../rpc/client";
import type { SubmitInstruction } from "../../../rpc/gen/rpc";
import { ProjectWire } from "../../projects/test-wire";
import { DRAFT_KEY } from "../detail/draftStorage";
import { composingDrafts, draftOf, stampOf, useDrafts } from "../detail/drafts";
import { conversation } from "../test-fixtures";
import { feedOf } from "./feed";
import { unsavedParts, useParts } from "./parts/parts";
import { lastRun, stopAndSend } from "./stopAndSend";
import { forgetWindow, outgoing, post, returning, returns } from "./submission";
import { SUBMISSIONS_KEY } from "./submitAttempts";
import { type Book, textHash, watchStop } from "./submitBook";

const task = "interrupted";
const first = "보내려던 글";
const next = "새 글";
const edit = (text: string) => useDrafts.getState().set(task, text);

beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  edit(first);
});

// Separate module memory and delayed storage events, as in two windows.
async function open() {
  vi.resetModules();
  const events = vi.spyOn(window, "addEventListener");
  const [drafts, send, queue, parts] = await Promise.all([
    import("../detail/drafts"),
    import("./submission"),
    import("./queueReturns"),
    import("./parts/parts"),
  ]);
  for (const [event, listener] of events.mock.calls)
    if (event === "storage") window.removeEventListener(event, listener);
  events.mockRestore();
  return { ...drafts, ...send, ...queue, ...parts };
}

function interrupt(recheck?: () => Promise<undefined>) {
  const wire = new ProjectWire();
  wire.client.start();
  const feed = feedOf(wire.client, task);
  feed.accept(conversation(task, { turn: { id: "turn", by: "user", startedMs: 1 } }));
  const done = stopAndSend(wire.client, feed, "turn", outgoing(task), recheck);
  const ready = vi.waitFor(() => expect(wire.requests("agents.interrupt")).toHaveLength(1));
  const finish = async (confirmed = false) => {
    if (confirmed) {
      feed.accept(conversation(task, { head: 2 }));
      wire.reply("agents.interrupt", {});
    } else wire.fail("agents.interrupt");
    await done;
    wire.client.stop();
    expect(wire.requests("agents.submit")).toHaveLength(0);
  };
  return { ready, finish, wire, feed, done };
}

function fail(fault: string) {
  if (fault === "lock") vi.spyOn(navigator.locks, "request").mockRejectedValue(new Error("lock denied"));
  else {
    const get = Storage.prototype.getItem;
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
      if (name === SUBMISSIONS_KEY) throw new Error("cannot read");
      return get.call(this, name);
    });
  }
}

test.each([
  ["read", false],
  ["lock", false],
  ["read", true],
  ["lock", true],
] as const)(
  "the original survives a persistent %s failure after interrupt (confirmed %s)",
  async (fault, confirmed) => {
    const press = interrupt();
    await press.ready;
    edit(next);
    fail(fault);
    await press.finish(confirmed);
    vi.restoreAllMocks();
    const reopened = await open();
    expect(reopened.draftOf(task).text).toBe(next);
    expect(reopened.outAs(task, first)).toBeUndefined();
    const kept = reopened.returns(task);
    expect(kept).toMatchObject([{ text: first, notSent: true }]);
    expect(await reopened.restore(task, kept[0]!.instruction, kept[0])).toBe(true);
    const restored = await open();
    expect(restored.draftOf(task).text).toBe(next + "\n\n" + first);
    expect(restored.returns(task)).toEqual([]);
  },
);

test.each([true, false])("another window can dismiss the command once (interrupt confirmed %s)", async (confirmed) => {
  useDrafts.getState().write(task, "/review 파일", { origin: "typed", name: "review" });
  const press = interrupt();
  await press.ready;
  expect(returns(task)).toEqual([]);
  edit(next);
  const peer = await open();
  const kept = peer.returns(task);
  try {
    expect(kept).toMatchObject([{ text: "/review 파일", command: "review", notSent: true }]);
    expect(peer.returned(task, kept[0]!.instruction, kept[0])).toBeTruthy();
  } finally {
    await press.finish(confirmed);
  }
  expect(draftOf(task).text).toBe(next);
  expect((await open()).returns(task)).toEqual([]);
});

test.each([true, false])(
  "a peer settling the older call leaves no fresh recovery (interrupt confirmed %s)",
  async (confirmed) => {
    await post({ id: task, missed: vi.fn() }, outgoing(task), "queue", async () => {
      throw new RpcError("connection_lost");
    });
    const press = interrupt();
    await press.ready;
    edit(next);
    const peer = await open();
    const number = peer.outAs(task, first)!;
    expect(peer.returns(task)).toEqual([{ instruction: number, text: first }]);
    expect(peer.known(task, [number])).toHaveLength(1);
    await press.finish(confirmed);
    const reopened = await open();
    expect(reopened.outAs(task, first)).toBeUndefined();
    expect(reopened.returns(task)).toEqual([]);
    expect(reopened.draftOf(task).text).toBe(next);
  },
);

test("a failed draft save cannot release the only durable copy after a refused interrupt", async () => {
  const press = interrupt();
  await press.ready;
  edit(next);
  const save = Storage.prototype.setItem;
  const fault = vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
    if (name === DRAFT_KEY) throw new Error("quota");
    save.call(this, name, value);
  });
  await press.finish();
  fault.mockRestore();
  const peer = await open();
  expect(peer.draftOf(task).text).toBe(next);
  expect(peer.returns(task)).toMatchObject([{ text: first, notSent: true }]);
});

test("a later interrupt preserves the previous abandoned copy beside its own cancelled recheck", async () => {
  const firstPress = interrupt();
  await firstPress.ready;
  edit(next);
  fail("lock");
  await firstPress.finish();
  vi.restoreAllMocks();
  const secondPress = interrupt(async () => undefined);
  await secondPress.ready;
  edit("더 고친 글");
  await secondPress.finish(true);
  const peer = await open();
  expect(peer.draftOf(task).text).toBe("더 고친 글\n\n" + next);
  expect(peer.returns(task)).toMatchObject([{ text: first, notSent: true }]);
});

test("the interrupt protects a legacy request without changing an owned withdrawal or its images", async () => {
  const pending = { task, requestId: "earlier", how: "queue", hash: textHash(first) };
  const withdrawn = { task, instruction: "row", text: "예약", images: ["pic"], owner: "peer" };
  localStorage.setItem(SUBMISSIONS_KEY, JSON.stringify({ sent: [pending], back: [withdrawn] }));
  const press = interrupt();
  await press.ready;
  edit(next);
  fail("read");
  await press.finish();
  vi.restoreAllMocks();
  const peer = await open();
  for (let i = 0; i < 100; i++) peer.submission("other-" + i, "other", "queue");
  peer.forgetWindow();
  expect(peer.outAs(task, first)).toBe("earlier");
  expect(peer.returns(task)).toEqual([
    { instruction: "row", text: "예약", images: ["pic"], owner: "peer" },
    { instruction: "earlier", text: first },
  ]);
  const independent = watchStop("another-task", "stamp", "hash", { text: "별도 원문" });
  expect(peer.known(task, ["earlier"])).toHaveLength(1);
  const book = JSON.parse(localStorage.getItem(SUBMISSIONS_KEY)!) as Book;
  expect(book.stops).toEqual([independent]);
  expect((await open()).returns(task)).toMatchObject([{ instruction: "row", owner: "peer", images: ["pic"] }]);
});

test("the saved interruption carries its image IDs through manual recovery", async () => {
  const stop = watchStop(task, outgoing(task).stamp, "image-hash", { text: first, images: ["pic"] })!;
  edit(next);
  const peer = await open();
  const kept = peer.returns(task);
  expect(kept).toMatchObject([{ instruction: stop.key, text: first, images: ["pic"], notSent: true }]);
  expect(await peer.restore(task, stop.key, kept[0])).toBe(true);
  const restored = await open();
  expect(restored.returns(task)).toEqual([]);
  expect(restored.partsOf(task).images.map(({ id }) => id)).toEqual(["pic"]);
});

test("after a restart equal words alone do not hide a missing interrupt attachment", async () => {
  const stop = watchStop(task, outgoing(task).stamp, "image-hash", { text: first, images: ["pic"] })!;
  const peer = await open();
  const kept = peer.returns(task);
  expect(kept).toMatchObject([{ instruction: stop.key, text: first, images: ["pic"], notSent: true }]);
  expect(await peer.restore(task, stop.key, kept[0])).toBe(true);
  const restored = await open();
  expect(restored.returns(task)).toEqual([]);
  expect(restored.draftOf(task).text).toBe(first);
  expect(restored.partsOf(task).images.map(({ id }) => id)).toEqual(["pic"]);
});

test.each(["same", "retyped"])(
  "a peer's %s submission consumes the interrupt even if the waiting window loses its lock",
  async (kind) => {
    const press = interrupt();
    await press.ready;
    const peer = await open();
    if (kind === "retyped") peer.useDrafts.getState().set(task, first);
    const outcome = await peer.post(
      { id: task, missed: vi.fn() },
      peer.outgoing(task),
      "queue",
      async ({ requestId, content }) => ({
        id: requestId,
        content,
        state: "queued",
        version: 1,
        atMs: 1,
        reason: null,
      }),
    );
    expect(outcome).toEqual({ how: "queue" });
    peer.useDrafts.getState().set(task, next);
    fail("lock");
    await press.finish();
    vi.restoreAllMocks();
    const restored = await open();
    expect(restored.draftOf(task).text).toBe(next);
    expect(restored.returns(task)).toEqual([]);
  },
);

test("an unfinished syllable cannot prove that the interrupted text was saved", async () => {
  const press = interrupt();
  await press.ready;
  edit(next);
  const initial = { text: next, stamp: stampOf(task), editor: true, saved: true };
  composingDrafts.add(task);
  try {
    useDrafts.getState().compose(task, first, initial);
    await press.finish();
  } finally {
    composingDrafts.delete(task);
  }
  edit(next);
  expect((await open()).returns(task)).toMatchObject([{ text: first, notSent: true }]);
});

test.each(["accepted", "lost", "quoted"])(
  "a later %s submission takes only the matching interrupted copy",
  async (outcome) => {
    const one = interrupt();
    await one.ready;
    edit(next);
    fail("lock");
    await one.finish();
    vi.restoreAllMocks();
    const two = interrupt();
    await two.ready;
    await two.finish();
    const peer = await open();
    const archived = peer.returns(task);
    expect(archived).toMatchObject([{ text: first, notSent: true }]);
    peer.returning(task, "withdrawn", first, undefined, undefined, "owner");
    peer.returning(task, "other", first, undefined, undefined, undefined, true);
    peer.useDrafts.getState().set(task, first);
    if (outcome === "quoted")
      peer.useParts.getState().change(task, (now) => ({
        ...now,
        quotes: [{ id: "q", text: "인용", source: { kind: "file", path: "file" }, note: "", atMs: 1, masked: 0 }],
      }));
    let number = "";
    await peer.post({ id: task, missed: vi.fn() }, peer.outgoing(task), "queue", async ({ requestId, content }) => {
      number = requestId;
      if (outcome === "lost") {
        peer.useDrafts.getState().set(task, next);
        throw new Error("lost");
      }
      return { id: requestId, content, state: "queued", version: 1, atMs: 1, reason: null };
    });
    expect(number).not.toBe("");
    expect((await open()).returns(task)).toEqual([
      ...(outcome === "quoted" ? archived : []),
      { instruction: "withdrawn", text: first, owner: "owner" },
      { instruction: "other", text: first, notSent: true },
      ...(outcome === "lost" ? [{ instruction: number, text: first }] : []),
    ]);
  },
);

test.each(["restart", "refused", "unmarked"])(
  "a whole command keeps its confirmed meaning across %s",
  async (state) => {
    const text = "/review";
    useDrafts.getState().write(task, text, { origin: "typed" });
    useDrafts.getState().write(task, text, { origin: "typed", name: "review", late: true });
    const press = interrupt();
    await press.ready;
    if (state === "unmarked") useDrafts.getState().write(task, text, { origin: "outside" });
    const early = state === "restart" ? await open() : undefined;
    await press.finish();
    const peer = early ?? (await open());
    expect(peer.outgoing(task).content).toEqual(
      state === "unmarked" ? { type: "text", text } : { type: "command", name: "review", args: "" },
    );
    expect(peer.returns(task)).toEqual([]);
  },
);

test("a matching hash never takes an archived copy with different images", async () => {
  const old = watchStop(task, stampOf(task), textHash(first), { text: first, images: ["old"] })!;
  watchStop(task, stampOf(task), textHash(next), { text: next });
  await post({ id: task, missed: vi.fn() }, outgoing(task), "queue", async ({ requestId, content }) => ({
    id: requestId,
    content,
    state: "queued",
    version: 1,
    atMs: 1,
    reason: null,
  }));
  expect((await open()).returns(task)).toContainEqual({
    instruction: old.key,
    text: first,
    images: ["old"],
    notSent: true,
  });
});

test("a whole command is submitted and consumed under its newly saved revision", async () => {
  const text = "/review";
  useDrafts.getState().write(task, text, { origin: "typed" });
  useDrafts.getState().write(task, text, { origin: "typed", name: "review", late: true });
  const { wire, feed, ready, done } = interrupt();
  await ready;
  feed.accept(conversation(task, { head: 2 }));
  wire.reply("agents.interrupt", {});
  await vi.waitFor(() => expect(wire.requests("agents.submit")).toHaveLength(1));
  const { requestId, content } = wire.request("agents.submit").params as SubmitInstruction;
  expect(content).toEqual({ type: "command", name: "review", args: "" });
  wire.reply("agents.submit", { id: requestId, content, state: "accepted", version: 1, atMs: 1, reason: null });
  await done;
  wire.client.stop();
  const peer = await open();
  expect(peer.draftOf(task).text).toBe("");
  expect(peer.returns(task)).toEqual([]);
});

test("a transient read cannot promote an unanswered plain instruction to a command before interrupting", async () => {
  const text = "/review";
  useDrafts.getState().write(task, text, { origin: "typed" });
  await post({ id: task, missed: vi.fn() }, outgoing(task), "queue", async () => {
    throw new RpcError("connection_lost");
  });
  forgetWindow();
  useDrafts.getState().write(task, text, { origin: "typed", name: "review", late: true });
  fail("read");
  const stale = outgoing(task);
  expect(stale.content.type).toBe("command");
  vi.restoreAllMocks();
  const wire = new ProjectWire();
  const call = vi.spyOn(wire.client, "call");
  const feed = feedOf(wire.client, task);
  feed.accept(conversation(task, { turn: { id: "turn", by: "user", startedMs: 1 } }));
  await stopAndSend(wire.client, feed, "turn", stale);
  expect(call.mock.calls.some(([method]) => method === "agents.interrupt")).toBe(false);
  const peer = await open();
  expect(peer.outgoing(task).content).toEqual({ type: "text", text });
  expect(lastRun(task).requestId).toBe(peer.outAs(task, text));
});

test.each(["quote", "image", "upload", "unsaved", "composing"])(
  "an interrupt still waiting for the lock must not stop the answer after a change to %s",
  async (kind) => {
    const key = "devbox.agentParts";
    const quote = {
      id: "q",
      text: "인용",
      source: { kind: "file" as const, path: "a" },
      note: "첫 의견",
      edit: "v1",
      atMs: 1,
      masked: 0,
    };
    const local = useParts.getState();
    local.change(task, () => ({ images: [], pending: [], quotes: [quote] }));
    await navigator.locks.request(DRAFT_KEY, () => {});
    const draft = outgoing(task);
    const wire = new ProjectWire();
    const call = vi.spyOn(wire.client, "call");
    const feed = feedOf(wire.client, task);
    feed.accept(conversation(task, { turn: { id: "turn", by: "user", startedMs: 1 } }));
    const revised = { ...quote, note: "새 의견", edit: "v2" };
    let done!: Promise<void>;
    try {
      await navigator.locks.request(DRAFT_KEY, () => {
        done = stopAndSend(wire.client, feed, "turn", draft);
        expect(lastRun(task).running).toBe(true);
        // The other writer owns this lock. Its storage event is still on the way.
        if (kind === "unsaved") {
          const write = Storage.prototype.setItem;
          vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, name, value) {
            if (name !== key) write.call(this, name, value);
          });
          local.change(task, (now) => ({ ...now, quotes: [revised] }));
          expect(unsavedParts(task)).toBe(true);
        } else if (kind === "composing") composingDrafts.add(task);
        else
          localStorage.setItem(
            key,
            JSON.stringify({
              [task]: {
                images: kind === "image" ? [{ id: "pic", mime: "image/png", name: "photo", size: 10 }] : [],
                pending: kind === "upload" ? [{ id: "upload", name: "photo" }] : [],
                quotes: [kind === "quote" ? revised : quote],
              },
            }),
          );
      });
      await done;
      expect(call.mock.calls.some(([method]) => method === "agents.interrupt" || method === "agents.submit")).toBe(
        false,
      );
      expect(draftOf(task).text).toBe(first);
      expect(lastRun(task).message).toBeTruthy();
      expect(localStorage.getItem(SUBMISSIONS_KEY)).toBeNull();
    } finally {
      vi.restoreAllMocks();
      composingDrafts.delete(task);
      local.change(task, () => ({ images: [], pending: [], quotes: [] }));
      await navigator.locks.request(DRAFT_KEY, () => {});
    }
  },
);

test.each(["same", "suffix", "conversion"])(
  "a refused retry cannot discard its only durable copy (%s)",
  async (kind) => {
    const one = interrupt();
    await one.ready;
    edit(next);
    fail("lock");
    await one.finish();
    vi.restoreAllMocks();
    const two = interrupt();
    await two.ready;
    await two.finish();
    expect(returns(task)).toMatchObject([{ text: first, notSent: true }]);
    edit(first);
    const visible = kind === "same" ? first : next + "\n\n" + first;
    let id = "";
    let blocked = false;
    await post({ id: task, missed: vi.fn() }, outgoing(task), "queue", async ({ requestId }) => {
      id = requestId;
      edit(next);
      const set = Storage.prototype.setItem;
      vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
        if (key === DRAFT_KEY) throw new Error("draft quota");
        if (
          kind === "conversion" &&
          !blocked &&
          key === SUBMISSIONS_KEY &&
          JSON.parse(value).back.some((r: { instruction: string }) => r.instruction === id)
        ) {
          blocked = true;
          throw new Error("book quota");
        }
        set.call(this, key, value);
      });
      edit(visible);
      throw new RpcError("agents.chat_changed");
    });
    vi.restoreAllMocks();
    expect(draftOf(task).text).toBe(visible);
    expect(blocked).toBe(kind === "conversion");
    returning("independent", "new", "other");
    const saved = () => JSON.parse(localStorage.getItem(SUBMISSIONS_KEY)!) as Book;
    const receipt = () => saved().sent.find((row) => row.requestId === id);
    const backup = () => saved().back.find((row) => row.instruction === id);
    if (blocked) {
      expect(receipt()).toMatchObject({ outcome: "refused", copy: { text: first } });
      expect(backup()).toBeUndefined();
    } else {
      expect(receipt()).toBeUndefined();
      expect(backup()).toMatchObject({ text: first, notSent: true });
    }
    const peer = await open();
    expect(peer.draftOf(task).text).toBe(next);
    const kept = peer.returns(task);
    expect(kept).toEqual([{ instruction: id, text: first, notSent: true }]);
    expect(await peer.restore(task, id, kept[0])).toBe(true);
    const restored = await open();
    expect(restored.draftOf(task).text).toBe(next + "\n\n" + first);
    expect(restored.returns(task)).toEqual([]);
    expect(receipt()).toBeUndefined();
    expect(backup()).toBeUndefined();
  },
);

test.each(["command", "image", "composition"])("matching words alone cannot retire a refused %s", async (kind) => {
  const command = kind === "command" ? "review" : undefined;
  const text = command ? "/review" : first;
  const images = kind === "image" ? ["pic"] : undefined;
  if (command) useDrafts.getState().write(task, text, { origin: "typed", name: command });
  if (images)
    useParts
      .getState()
      .change(task, (now) => ({ ...now, images: [{ id: "pic", mime: "image/png", name: "photo", size: 10 }] }));
  let id = "";
  await post({ id: task, missed: vi.fn() }, outgoing(task), "queue", async ({ requestId }) => {
    id = requestId;
    if (command) useDrafts.getState().write(task, text, { origin: "outside" });
    if (images) useParts.getState().change(task, (now) => ({ ...now, images: [] }));
    if (kind === "composition") {
      edit(next);
      const peer = await open();
      peer.useDrafts
        .getState()
        .compose(task, text, { text: next, stamp: peer.stampOf(task), saved: true, editor: true });
    }
    throw new RpcError("agents.chat_changed");
  });
  if (kind === "composition") edit(next);
  const peer = await open();
  expect(peer.draftOf(task).text).toBe(kind === "composition" ? next : text);
  expect(peer.draftOf(task).command).toBeUndefined();
  expect(peer.partsOf(task).images).toEqual([]);
  expect(peer.returns(task)).toEqual([{ instruction: id, text, command, images, notSent: true }]);
});
