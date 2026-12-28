import type { QueuedInstruction } from "../../../rpc/gen/rpc";
import { conversation } from "../test-fixtures";
import { contentKey } from "./content";
import type { SendHow } from "./useSend";

vi.mock("./useFeed", () => ({ useFates: vi.fn() }));
vi.mock("./parts/upload", () => ({ uploadTasks: () => [], dropUploads: vi.fn() }));

const task = "pending";
const feed = { id: task, missed: () => {} };
const name = "devbox.chatSubmits";
const first = "보낼 원문";
const other = "다시 작성 중";
const image = { id: "p", mime: "image/png", name: "one.png", size: 16 };
const queued = (id: string): QueuedInstruction => ({
  id,
  content: { type: "text", text: first },
  state: "queued",
  version: 1,
  atMs: 1,
  reason: null,
});

function atQuota(unwritable = false) {
  const save = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (unwritable || value.length > (this.getItem(key)?.length ?? 0)) throw new Error("quota");
    save.call(this, key, value);
  });
}

// Each window has independent memory and timers, with delayed storage events.
async function open() {
  vi.resetModules();
  const events = vi.spyOn(window, "addEventListener");
  const [drafts, send, parts, rpc, queue] = await Promise.all([
    import("../detail/drafts"),
    import("./submission"),
    import("./parts/parts"),
    import("../../../rpc/client"),
    import("./queueReturns"),
  ]);
  for (const [event, listener] of events.mock.calls)
    if (event === "storage") window.removeEventListener(event, listener);
  events.mockRestore();
  const write = (text: string) => drafts.useDrafts.getState().set(task, text);
  const begin = async (how: SendHow = "queue") => {
    let resolve!: (value: QueuedInstruction) => void;
    let reject!: (error: Error) => void;
    const reply = new Promise<QueuedInstruction>((yes, no) => {
      resolve = yes;
      reject = no;
    });
    let start!: (id: string) => void;
    const ready = new Promise<string>((done) => {
      start = done;
    });
    const out = send.outgoing(task);
    const done = send.post(feed, out, how, ({ requestId }) => {
      start(requestId);
      return reply;
    });
    const id = await ready;
    return {
      id,
      key: contentKey(out.content),
      answer: (state: QueuedInstruction["state"] = "queued") => {
        resolve({ ...queued(id), state });
        return done;
      },
      fail: (code: "connection_lost" | "agents.chat_changed" | "result_unknown" | "request_capacity") => {
        reject(new rpc.RpcError(code));
        return done;
      },
    };
  };
  return { ...drafts, ...send, ...parts, ...queue, RpcError: rpc.RpcError, begin, write };
}

beforeEach(() => localStorage.clear());
afterEach(() => vi.restoreAllMocks());

test.each([true, false])("capacity refusal keeps an earlier unknown delivery visible (%s)", async (retry) => {
  const client = await open();
  client.write(first);
  const initial = await client.begin();
  if (retry) await initial.fail("result_unknown");
  const latest = retry ? await client.begin() : initial;
  expect(latest.id).toBe(initial.id);
  const result = await latest.fail("request_capacity");
  if (!result || !("notice" in result)) throw new Error("missing refusal");
  const message = client.unsentText(result.notice);
  if (retry) {
    expect(message).toContain("결과 확인 필요");
    expect(message).not.toContain("잠시 뒤 다시 시도");
    expect(result.notice.requestId).toBe(initial.id);
    expect((await open()).outAs(task, first)).toBe(initial.id);
  } else {
    expect(message).toContain("새 요청을 실행하지 않았습니다");
    expect(message).not.toContain("결과 확인 필요");
    expect((await open()).outAs(task, first)).toBeUndefined();
  }
});

test("a first capacity refusal with an unwritable receipt does not claim an earlier send", async () => {
  const client = await open();
  client.write(first);
  const press = await client.begin();
  atQuota(true);
  const result = await press.fail("request_capacity");
  if (!result || !("notice" in result)) throw new Error("missing refusal");
  const message = client.unsentText(result.notice);
  expect(message).toContain("결과 확인 필요");
  expect(message).not.toContain("이전 전송");
  expect(client.draftOf(task).text).toBe(first);
  expect(client.outAs(task, first)).toBe(press.id);
});

test.each(["concurrent", "reopened"])(
  "an accepted receipt in a %s window consumes the same saved revision even when the first reply is lost",
  async (order) => {
    const a = await open();
    a.write(first);
    const press = await a.begin("send");
    if (order === "reopened") await press.fail("connection_lost");
    const b = await open();
    const other = await b.begin("send");
    expect(other.id).toBe(press.id);
    await other.answer("accepted");
    if (order === "concurrent") await press.fail("connection_lost");
    const c = await open();
    expect(c.draftOf(task).text).toBe("");
    expect(c.returns(task)).toEqual([]);
    expect(c.outAs(task, first)).toBeUndefined();
    c.write(first);
    const deliberate = await c.begin("send");
    expect(deliberate.id).not.toBe(press.id);
    await deliberate.answer("accepted");
  },
);

const duringTurn = (id: string | null) => ({
  ...feed,
  conversation: () => conversation(task, { turn: id ? { id, by: "user", startedMs: 1 } : null }),
});

async function abandonedSteer() {
  const a = await open();
  a.write(first);
  const press = await a.begin({ steer: "old" });
  a.forgetWindow();
  return { id: press.id, b: await open() };
}

test.each(["send", "queue", "steer"] as const)(
  "an abandoned steer after its turn uses only the explicit %s press and the same number",
  async (mode) => {
    const { id, b } = await abandonedSteer();
    const current = duringTurn(mode === "send" ? null : "next");
    const how = mode === "steer" ? { steer: "next" } : mode;
    const submit = vi.fn(async ({ requestId }: { requestId: string }) => queued(requestId));
    await b.post(current, b.outgoing(task), how, submit);
    expect(submit).toHaveBeenCalledTimes(1);
    expect(submit.mock.calls[0]?.[0]).toMatchObject({
      requestId: id,
      how: mode === "steer" ? { type: mode, turn: "next" } : { type: mode },
    });
    const reopened = await open();
    expect(reopened.draftOf(task).text).toBe("");
    expect(reopened.outAs(task, first)).toBeUndefined();
  },
);

test.each(["cancel", "refused", "turn"])(
  "a new press after a steer can be %s without changing the old receipt",
  async (kind) => {
    const { id, b } = await abandonedSteer();
    const how = kind === "turn" ? { steer: "next" } : "queue";
    const request = vi.fn(async ({ requestId }: { requestId: string }) => {
      expect(requestId).toBe(id);
      if (kind === "cancel") return undefined;
      throw new b.RpcError("agents.chat_changed");
    });
    await b.post(duringTurn("next"), b.outgoing(task), how, request);
    expect(request).toHaveBeenCalledOnce();
    const c = await open();
    expect(c.submission(task, first, "queue")).toEqual({ requestId: id, how: { steer: "old" } });
    const next = vi.fn(async ({ requestId }: { requestId: string }) => queued(requestId));
    await c.post(duringTurn(null), c.outgoing(task), "send", next);
    expect(next.mock.calls[0]?.[0]).toMatchObject({ requestId: id, how: { type: "send" } });
  },
);

test.each(["first", "last"])("the original steer loses its reply %s while another mode is refused", async (order) => {
  const a = await open();
  a.write(first);
  const old = await a.begin({ steer: "old" });
  const b = await open();
  await b.post(duringTurn("next"), b.outgoing(task), "queue", async () => {
    if (order === "first") await old.fail("connection_lost");
    throw new b.RpcError("agents.chat_changed");
  });
  if (order === "last") await old.fail("connection_lost");
  const c = await open();
  expect(c.submission(task, first, "send")).toEqual({ requestId: old.id, how: { steer: "old" } });
});

test.each(["agents.folder_trust", "agents.work_running", "agents.seats_full"] as const)(
  "an explicit press after an old steer can complete its %s confirmation",
  async (code) => {
    const { id, b } = await abandonedSteer();
    const confirmed = vi.fn(async () => queued(id));
    const response = await b.post(duringTurn(null), b.outgoing(task), "send", async (request, during) => {
      expect(request).toMatchObject({ requestId: id, how: { type: "send" } });
      await during(async () => {
        throw new b.RpcError(code);
      }).catch(() => {});
      return during(confirmed);
    });
    expect(confirmed).toHaveBeenCalledOnce();
    expect(response).toEqual({ how: "send" });
    expect((await open()).outAs(task, first)).toBeUndefined();
  },
);

test("a different intervention during confirmation is never authorized by the old press", async () => {
  const { id, b } = await abandonedSteer();
  const confirmed = vi.fn(async () => queued(id));
  const c = await open();
  await b.post(duringTurn(null), b.outgoing(task), "send", async (_, during) => {
    await during(async () => {
      throw new b.RpcError("agents.folder_trust");
    }).catch(() => {});
    let started!: () => void;
    const ready = new Promise<void>((resolve) => {
      started = resolve;
    });
    void c.post(duringTurn("next"), c.outgoing(task), { steer: "next" }, () => {
      started();
      return new Promise(() => {});
    });
    await ready;
    return during(confirmed);
  });
  expect(confirmed).not.toHaveBeenCalled();
  expect((await open()).outAs(task, first)).toBe(id);
});

test("an abandoned steer already taken by the daemon never retries with a fresh number", async () => {
  const { id, b } = await abandonedSteer();
  const submit = vi.fn(async (_request: { requestId: string }) => {
    throw new b.RpcError("agents.instruction_reused");
  });
  const result = await b.post(duringTurn(null), b.outgoing(task), "send", submit);
  expect(submit).toHaveBeenCalledTimes(1);
  expect(submit.mock.calls[0]?.[0]).toMatchObject({ requestId: id, how: { type: "send" } });
  expect(result).toMatchObject({ notice: { why: { code: "agents.instruction_reused" }, requestId: id } });
  const reopened = await open();
  expect(reopened.draftOf(task).text).toBe(first);
  expect(reopened.outAs(task, first)).toBe(id);
});

test("an abandoned steer needs a known change of turn and a durable reservation", async () => {
  const { id, b } = await abandonedSteer();
  const submit = vi.fn(async () => queued(id));
  const out = b.outgoing(task);
  const uncertain = { notice: { why: "uncertain", requestId: id } };
  expect(await b.post(feed, out, "queue", submit)).toMatchObject(uncertain);
  expect(await b.post(duringTurn("old"), out, "queue", submit)).toMatchObject(uncertain);
  expect(await b.post(duringTurn("next"), out, { steer: "stale" }, submit)).toMatchObject(uncertain);
  atQuota(true);
  expect(await b.post(duringTurn(null), out, "send", submit)).toMatchObject({ notice: { why: "storage" } });
  expect(submit).not.toHaveBeenCalled();
  expect(b.outAs(task, first)).toBe(id);
  expect(b.draftOf(task).text).toBe(first);
});

test.each(["plain", "command", "image"])(
  "another window can recover an unanswered %s after a hard close",
  async (kind) => {
    const a = await open();
    const command = kind === "command" ? "review" : undefined;
    const text = command ? "/review " + first : first;
    if (command) a.useDrafts.getState().write(task, text, { name: command, origin: "typed" });
    else a.write(text);
    if (kind === "image") a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
    const b = await open();
    const press = await a.begin();
    b.write(other);
    // No catch/finally runs on a hard close. Previous attempt leases have since expired.
    a.forgetWindow();
    vi.spyOn(Date, "now").mockReturnValue(Date.now() + 60_000);
    const reopened = await open();
    expect(reopened.draftOf(task).text).toBe(other);
    expect(reopened.outAs(task, press.key)).toBe(press.id);
    expect(reopened.returns(task)).toEqual([
      { instruction: press.id, text, command, images: kind === "image" ? ["p"] : undefined },
    ]);
    expect(await reopened.restore(task, press.id)).toBe(true);
    const restored = await open();
    expect(restored.draftOf(task).text).toBe(other + "\n\n" + text);
    expect(restored.returns(task)).toEqual([]);
    expect(restored.outAs(task, press.key)).toBe(press.id);
    expect(restored.partsOf(task).images).toEqual(kind === "image" ? [image] : []);
  },
);

test("quota exhaustion after an edit cannot lose the only copy of the initial text", async () => {
  const a = await open();
  a.write(first);
  const press = await a.begin();
  a.write(other);
  const full = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  await press.fail("connection_lost");
  full.mockRestore();
  a.forgetWindow();
  const b = await open();
  expect(b.returns(task)).toMatchObject([{ instruction: press.id, text: first }]);
  expect(b.draftOf(task).text).toBe(other);
  b.known(task, [press.id]);
  expect((await open()).returns(task)).toEqual([]);
  expect(localStorage.getItem(name)).not.toContain(first);
});

test.each(["refusal first", "loss first", "closed window", "both refused"])(
  "one refusal cannot settle another window's request (%s)",
  async (order) => {
    const a = await open();
    a.write(first);
    const b = await open();
    const one = await a.begin();
    const two = await b.begin();
    expect(two.id).toBe(one.id);
    if (order === "loss first") await two.fail("connection_lost");
    if (order === "closed window") b.forgetWindow();
    await one.fail("agents.chat_changed");
    if (order === "refusal first") await two.fail("connection_lost");
    if (order === "both refused") await two.fail("agents.chat_changed");
    const c = await open();
    expect(c.draftOf(task).text).toBe(first);
    if (order === "both refused") {
      expect(c.outAs(task, first)).toBeUndefined();
      expect(localStorage.getItem(name)).not.toContain(first);
      return;
    }
    expect(c.outAs(task, first)).toBe(one.id);
    const retry = await c.begin();
    expect(retry.id).toBe(one.id);
    await retry.answer();
    const resolved = await open();
    expect(resolved.outAs(task, first)).toBeUndefined();
    expect(resolved.returns(task)).toEqual([]);
    expect(resolved.draftOf(task).text).toBe("");
    expect(localStorage.getItem(name)).not.toContain(first);
  },
);

test("a refusal cannot discard the prior text when appending it to a newer draft exceeds quota", async () => {
  const a = await open();
  a.write(first);
  const press = await a.begin();
  a.write(other);
  atQuota();
  await press.fail("agents.chat_changed");
  vi.restoreAllMocks();
  a.forgetWindow();
  const b = await open();
  expect(b.draftOf(task).text).toBe(other);
  expect(b.returns(task)).toMatchObject([{ instruction: press.id, text: first }]);
  expect(b.outAs(task, first)).toBeUndefined();
});

test("cancelling a confirmation cannot remove an independent withdrawal of that same instruction", async () => {
  const a = await open();
  a.write(first);
  const b = await open();
  await a.post(feed, a.outgoing(task), "queue", async ({ requestId }, during) => {
    await during(async () => {
      throw new a.RpcError("agents.folder_trust");
    }).catch(() => {});
    b.returning(task, requestId, "회수한 글", undefined, undefined, "another-window");
    return undefined;
  });
  expect((await open()).returns(task)).toMatchObject([{ text: "회수한 글" }]);
});

test.each(["plain", "image"])("cancelling a confirmation releases the previous send mode for %s", async (kind) => {
  const a = await open();
  a.write(first);
  if (kind === "image") a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
  let firstId = "";
  await a.post(feed, a.outgoing(task), "send", async ({ requestId }, during) => {
    firstId = requestId;
    await during(async () => {
      throw new a.RpcError("agents.folder_trust");
    }).catch(() => {});
    return undefined;
  });
  const b = await open();
  const submit = vi.fn(async ({ requestId }: { requestId: string }) => {
    return queued(requestId);
  });
  await b.post(feed, b.outgoing(task), "queue", submit);
  expect(submit.mock.calls[0]?.[0]).toMatchObject({ requestId: firstId, how: { type: "queue" } });
  expect((await open()).draftOf(task).text).toBe("");
});

test.each(["full", "unwritable"])(
  "a cancellation with %s storage cannot turn a queue press into a send",
  async (quota) => {
    const a = await open();
    a.write(first);
    let original = "";
    await a.post(feed, a.outgoing(task), "send", async ({ requestId }, during) => {
      original = requestId;
      await during(async () => {
        atQuota(quota === "unwritable");
        throw new a.RpcError("agents.folder_trust");
      }).catch(() => {});
      return undefined;
    });
    vi.restoreAllMocks();
    a.forgetWindow();
    const b = await open();
    expect(b.draftOf(task).text).toBe(first);
    expect(b.outAs(task, first)).toBe(original);
    const submit = vi.fn(async ({ requestId }: { requestId: string }) => queued(requestId));
    const result = await b.post(feed, b.outgoing(task), "queue", submit);
    if (quota === "unwritable") {
      expect(submit).not.toHaveBeenCalled();
      expect(result).toMatchObject({ notice: { why: "uncertain", requestId: original } });
      expect(b.draftOf(task).text).toBe(first);
      expect(b.outAs(task, first)).toBe(original);
      await b.post(feed, b.outgoing(task), "send", submit);
    }
    expect(submit.mock.calls[0]?.[0]).toMatchObject({
      requestId: original,
      how: { type: quota === "full" ? "queue" : "send" },
    });
    expect((await open()).draftOf(task).text).toBe("");
  },
);

test("reusing a cancelled confirmation forgets the previous not-sent label before delivery", async () => {
  const a = await open();
  a.write(first);
  let original = "";
  await a.post(feed, a.outgoing(task), "send", async ({ requestId }) => {
    original = requestId;
    a.write(other);
    a.composingDrafts.add(task);
    return undefined;
  });
  a.composingDrafts.delete(task);
  const b = await open();
  expect(b.returns(task)).toMatchObject([{ instruction: original, notSent: true }]);
  b.write(first);
  const retry = await b.begin();
  expect(retry.id).toBe(original);
  const waiting = b.returns(task)[0]?.notSent;
  b.write(other);
  await retry.fail("connection_lost");
  const restored = (await open()).returns(task);
  expect(waiting).toBeUndefined();
  expect(restored).toMatchObject([{ instruction: original, text: first }]);
  expect(restored[0]?.notSent).toBeUndefined();
});

test("a cancellation at quota keeps the original number and words beside another draft", async () => {
  const a = await open();
  a.write(first);
  let original = "";
  await a.post(feed, a.outgoing(task), "send", async ({ requestId }, during) => {
    original = requestId;
    await during(async () => {
      a.write(other);
      atQuota();
      throw new a.RpcError("agents.work_running");
    }).catch(() => {});
    return undefined;
  });
  vi.restoreAllMocks();
  a.forgetWindow();
  const b = await open();
  expect(b.draftOf(task).text).toBe(other);
  expect(b.returns(task)).toMatchObject([{ instruction: original, text: first }]);
  expect(b.outAs(task, first)).toBe(original);
  expect(b.pendingText(task)).toBe(false);
});

test.each(["after", "before"])(
  "a refused peer request started %s cancellation cannot restore a cancelled send mode",
  async (order) => {
    const a = await open();
    a.write(first);
    const b = await open();
    let peer: Awaited<ReturnType<typeof b.begin>> | undefined;
    let original = "";
    const queue = vi.fn(async () => queued(original));
    let blocked: Awaited<ReturnType<typeof b.post>>;
    await a.post(feed, a.outgoing(task), "send", async ({ requestId }, during) => {
      original = requestId;
      if (order === "before") {
        blocked = await b.post(feed, b.outgoing(task), "queue", queue);
        peer = await b.begin("send");
      }
      await during(async () => {
        throw new a.RpcError("agents.folder_trust");
      }).catch(() => {});
      return undefined;
    });
    if (order === "before") {
      expect(queue).not.toHaveBeenCalled();
      expect(blocked).toMatchObject({ notice: { why: "uncertain", requestId: original } });
    }
    peer ??= await b.begin();
    expect(peer.id).toBe(original);
    await peer.fail("agents.chat_changed");
    const submit = vi.fn(async ({ requestId }: { requestId: string }) => queued(requestId));
    await a.post(feed, a.outgoing(task), "queue", submit);
    expect(submit.mock.calls[0]?.[0]).toMatchObject({ how: { type: "queue" } });
    expect(submit.mock.calls[0]?.[0].requestId).not.toBe(original);
  },
);

test("an older confirmation cannot change a new pending request's mode", async () => {
  const a = await open();
  a.write(first);
  const b = await open();
  const stale = vi.fn(async () => queued("old"));
  await a.post(feed, a.outgoing(task), "send", async (_, during) => {
    await during(async () => {
      throw new a.RpcError("agents.folder_trust");
    }).catch(() => {});
    const fresh = await b.begin();
    await fresh.fail("connection_lost");
    return during(stale);
  });
  expect(stale).not.toHaveBeenCalled();
  expect((await open()).submission(task, first, "send").how).toBe("queue");
});

test("cancelling a confirmation keeps a previous unanswered send's number and mode", async () => {
  const a = await open();
  a.write(first);
  const one = await a.begin();
  await one.fail("connection_lost");
  const b = await open();
  await b.post(feed, b.outgoing(task), "send", async (_, during) => {
    await during(async () => {
      throw new b.RpcError("agents.folder_trust");
    }).catch(() => {});
    return undefined;
  });
  const c = await open();
  expect(c.outAs(task, first)).toBe(one.id);
  expect(c.submission(task, first, "send")).toEqual({ requestId: one.id, how: "queue" });
});

test.each(["text", "image"])("a confirmed %s settles the original even after a later lost answer", async (kind) => {
  const a = await open();
  a.write(first);
  if (kind === "image") a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
  const b = await open();
  const one = await a.begin();
  const two = await b.begin();
  expect(two.id).toBe(one.id);
  await one.answer();
  await two.fail("connection_lost");
  const c = await open();
  expect(c.returns(task)).toEqual([]);
  expect(c.outAs(task, one.key)).toBeUndefined();
  expect(localStorage.getItem(name)).not.toContain(first);
  expect(c.draftOf(task).text).toBe("");
});

test("a receipt without a saved body is upgraded without changing its number or way", async () => {
  const a = await open();
  a.write(first);
  const legacy = { requestId: "old", task, hash: a.textHash(first), how: "queue", outcome: "unknown" };
  localStorage.setItem(name, JSON.stringify({ sent: [legacy], back: [] }));
  const press = await a.begin();
  expect(press.id).toBe("old");
  a.write(other);
  a.forgetWindow();
  const reopened = await open();
  expect(reopened.returns(task)).toMatchObject([{ instruction: "old", text: first }]);
  await press.answer();
  expect((await open()).returns(task)).toEqual([]);
});
