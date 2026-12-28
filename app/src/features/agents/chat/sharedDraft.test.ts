import type { QueuedInstruction } from "../../../rpc/gen/rpc";
import { editPlace } from "./queueEditing";

// Only storage and submission state are isolated per window. No live feed
// or upload jobs run in these tests.
vi.mock("./useFeed", () => ({ useFates: vi.fn() }));
vi.mock("./parts/upload", () => ({ uploadTasks: () => [], dropUploads: vi.fn() }));

const first = "처음 지시";
const saved = "다른 창의 새 지시";
const task = "shared";
const submit = { id: task, missed: () => {} };
const row = (id: string): QueuedInstruction => ({
  id,
  content: { type: "text", text: first },
  state: "queued",
  version: 1,
  atMs: 1,
  reason: null,
});

async function windowOf() {
  vi.resetModules();
  const watch = vi.spyOn(window, "addEventListener");
  const [drafts, send, back, rpc, parts] = await Promise.all([
    import("../detail/drafts"),
    import("./submission"),
    import("./queueReturns"),
    import("../../../rpc/client"),
    import("./parts/parts"),
  ]);
  for (const [name, listener] of watch.mock.calls) if (name === "storage") window.removeEventListener(name, listener);
  watch.mockRestore();
  return {
    ...drafts,
    ...send,
    ...back,
    ...parts,
    RpcError: rpc.RpcError,
    write: (value: string) => drafts.useDrafts.getState().set(task, value),
    text: () => drafts.draftOf(task).text,
    postDraft: (request: (id: string) => Promise<QueuedInstruction>) =>
      send.post(submit, send.outgoing(task), "queue", ({ requestId }) => request(requestId)),
  };
}
function full(key?: string) {
  const write = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, k, value) {
    if (!key || key === k) throw new Error("quota");
    write.call(this, k, value);
  });
}

beforeEach(() => localStorage.clear());
afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

test.each([saved, first])("an acknowledgement before the storage event keeps a rewrite of %s", async (words) => {
  const a = await windowOf();
  a.write(first);
  const b = await windowOf();
  await a.postDraft(async (id) => {
    b.write("다시 작성 중");
    b.write(words);
    return row(id);
  });
  expect((await windowOf()).text()).toBe(words);
});

test("a send waits until another window has released the shared draft lock", async () => {
  const a = await windowOf();
  a.write(first);
  let unlock!: () => void;
  const held = navigator.locks.request(
    "devbox.agentDrafts",
    () =>
      new Promise<void>((resolve) => {
        unlock = resolve;
      }),
  );
  const send = vi.fn(async (id: string) => row(id));
  const posting = a.postDraft(send);
  try {
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(send).not.toHaveBeenCalled();
  } finally {
    unlock();
    await held;
    await posting;
  }
  expect(send).toHaveBeenCalledTimes(1);
});

test("two windows crossing while they record one reservation share one request", async () => {
  const a = await windowOf();
  a.write(first);
  const b = await windowOf();
  const ids: string[] = [];
  const record = async (id: string) => {
    ids.push(id);
    return row(id);
  };
  let started: ReturnType<typeof b.postDraft> | undefined;
  const write = Storage.prototype.setItem;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, k, value) {
    if (k === "devbox.chatSubmits" && !started) {
      // B read the same draft while A's read-modify-write is still pending.
      started = Promise.resolve(undefined);
      started = b.postDraft(record);
    }
    write.call(this, k, value);
  });
  await a.postDraft(record);
  await started;
  expect(started).toBeDefined();
  expect(new Set(ids).size).toBe(1);
});

test("a press made in a stale window cannot repeat a confirmed reservation", async () => {
  const a = await windowOf();
  a.write(first);
  const b = await windowOf();
  const ids: string[] = [];
  const record = async (id: string) => {
    ids.push(id);
    return row(id);
  };
  await a.postDraft(record);
  await b.postDraft(record);
  expect(new Set(ids).size).toBe(1);
  a.write(first);
  await a.postDraft(record);
  expect(new Set(ids).size).toBe(2);
});

test.each([false, true])(
  "a queue acknowledgement before draft sync keeps the original number, legacy %s",
  async (legacy) => {
    const b = await windowOf();
    if (legacy)
      localStorage.setItem("devbox.agentDrafts", JSON.stringify({ state: { text: { [task]: first } }, version: 0 }));
    const a = await windowOf();
    if (!legacy) a.write(first);
    let id = "";
    await a.postDraft(async (request) => {
      id = request;
      throw new a.RpcError("connection_lost");
    });
    a.forgetWindow();
    expect(b.text()).toBe("");
    b.known(task, [id]);
    const reopened = await windowOf();
    expect(reopened.outAs(task, first)).toBe(id);
    expect(reopened.stampOf(task)).toBeTruthy();
    reopened.known(task, [id]);
    const settled = await windowOf();
    expect(settled.text()).toBe("");
    expect(settled.outAs(task, first)).toBeUndefined();
  },
);

test("an old unversioned receipt cannot be discarded while its matching original remains", async () => {
  localStorage.setItem("devbox.agentDrafts", JSON.stringify({ state: { text: { [task]: first } }, version: 0 }));
  const a = await windowOf();
  const { requestId } = a.submission(task, first, "queue");
  const b = await windowOf();
  b.known(task, [requestId]);
  expect(b.text()).toBe(first);
  expect(b.outAs(task, first)).toBe(requestId);
});

test("a lost response in one window cannot reuse a confirmed number after the same text is retyped", async () => {
  const a = await windowOf();
  a.write(first);
  const b = await windowOf();
  const ids: string[] = [];
  await a.postDraft(async (id) => {
    ids.push(id);
    throw new a.RpcError("connection_lost");
  });
  await b.postDraft(async (id) => {
    ids.push(id);
    return row(id);
  });
  expect(ids[1]).toBe(ids[0]);
  await a.useDrafts.persist.rehydrate();
  expect(a.text()).toBe("");
  a.write(first);
  await a.postDraft(async (id) => {
    ids.push(id);
    return row(id);
  });
  expect(ids).toHaveLength(3);
  expect(ids[2]).not.toBe(ids[0]);
});

test("plain text waits for a durable request number just as attachments do", async () => {
  const a = await windowOf();
  a.write(first);
  full("devbox.chatSubmits");
  const request = vi.fn(async (id: string) => row(id));
  await a.postDraft(request);
  expect(request).not.toHaveBeenCalled();
  expect(a.text()).toBe(first);
});

test("a real unanswered text keeps its number after 100 other conversations", async () => {
  const a = await windowOf();
  a.write(first);
  let unknown = "";
  await a.postDraft(async (id) => {
    unknown = id;
    throw new a.RpcError("connection_lost");
  });
  for (let i = 0; i < 100; i++) a.submission(`conversation-${i}`, "다른 지시", "queue");
  const reopened = await windowOf();
  expect(reopened.outAs(task, first)).toBe(unknown);
  expect(reopened.pendingText(task)).toBe(true);
});

test("a refused row stays on the daemon if its backup cannot be saved", async () => {
  const a = await windowOf();
  full("devbox.chatSubmits");
  const remove = vi.fn(async () => {});
  await a.takeBack(task, { ...row("r"), state: "refused" }, remove).catch(() => {});
  expect(remove).not.toHaveBeenCalled();
});

test("a returned reservation stays recoverable if the draft write fails", async () => {
  const a = await windowOf();
  a.write(saved);
  await a.takeBack(task, { ...row("r"), state: "refused" }, async () => full("devbox.agentDrafts")).catch(() => {});
  const b = await windowOf();
  expect(b.text()).toBe(saved);
  expect(b.returns(task)).toMatchObject([{ instruction: "r", text: first }]);
});

test("an edit keeps its original row revision even after another window retyped the identical text", () => {
  const edited = { instruction: "i", original: first, text: saved, version: 1 };
  expect(editPlace(edited, [{ ...row("i"), version: 3 }], "reading", undefined)).toMatchObject({
    state: "changed",
    version: 3,
  });
});

test.each(["", saved, first])(
  "a delayed press cannot use a snapshot that is no longer shown after another window wrote %s",
  async (next) => {
    const a = await windowOf();
    a.write(first);
    const b = await windowOf();
    const before = b.outgoing(task);
    await a.postDraft(async (id) => row(id));
    if (next) a.write(next);
    await b.useDrafts.persist.rehydrate();
    const submitRequest = vi.fn(async ({ requestId }: { requestId: string }) => row(requestId));
    await b.post(submit, before, "queue", submitRequest);
    expect(submitRequest).not.toHaveBeenCalled();
    expect((await windowOf()).text()).toBe(next);
  },
);

test("a disagreement in the two open reservation editors stays recoverable on reload", async () => {
  const a = await windowOf();
  const edit = { instruction: "r", original: first, text: first, version: 1 };
  a.storeEdit(task, edit);
  const b = await windowOf();
  const main = { ...edit, text: "주 창의 글" };
  const pop = { ...edit, text: "분리 창의 글" };
  a.storeEdit(task, main, edit);
  b.storeEdit(task, pop, edit);
  const after = await windowOf();
  expect(after.storedEdits()[task]).toEqual(main);
  expect(localStorage.getItem("devbox.agentDrafts")).toContain(pop.text);
  after.storeEdit(task, undefined, main);
  expect((await windowOf()).storedEdits()[task]).toEqual(pop);
});

test("a delayed result never clears Korean input in progress", async () => {
  const a = await windowOf();
  a.write(first);
  await a.postDraft(async (id) => {
    a.composingDrafts.add(task);
    return row(id);
  });
  expect(a.text()).toBe(first);
  expect((await windowOf()).text()).toBe(first);
});

test("storage failing during acknowledgement keeps the original and its number for recovery", async () => {
  const a = await windowOf();
  a.write(first);
  let request = "";
  const result = await a.postDraft(async (id) => {
    request = id;
    full("devbox.agentDrafts");
    return row(id);
  });
  expect(result).toMatchObject({ notice: { why: "uncertain" } });
  vi.restoreAllMocks();
  const b = await windowOf();
  expect(a.text()).toBe(first);
  expect(b.text()).toBe(first);
  expect(b.outAs(task, first)).toBe(request);
});

test("a second window's late confirmation cannot resurrect the draft already cleared by the first", async () => {
  const a = await windowOf();
  a.write(first);
  const b = await windowOf();
  let finishFirst!: (row: QueuedInstruction) => void;
  let finishSecond!: (row: QueuedInstruction) => void;
  const ids: string[] = [];
  const firstSend = a.postDraft(
    (id) =>
      new Promise((resolve) => {
        ids.push(id);
        finishFirst = resolve;
      }),
  );
  const secondSend = b.postDraft(
    (id) =>
      new Promise((resolve) => {
        ids.push(id);
        finishSecond = resolve;
      }),
  );
  await vi.waitFor(() => expect(ids).toHaveLength(2));
  expect(ids[0]).toBe(ids[1]);
  const accepted: QueuedInstruction = { ...row(ids[0]!), state: "accepted" };
  finishFirst(accepted);
  await firstSend;
  await b.useDrafts.persist.rehydrate();
  expect(b.text()).toBe("");
  finishSecond(accepted);
  await secondSend;
  expect(b.text()).toBe("");
  expect((await windowOf()).text()).toBe("");
});

test("denied locks never fall through to an unprotected send or withdrawal", async () => {
  const a = await windowOf();
  a.write(first);
  const locks = vi.spyOn(navigator.locks, "request").mockRejectedValue(new Error("denied"));
  const send = vi.fn(async (id: string) => row(id));
  const remove = vi.fn(async () => {});
  try {
    expect(await a.postDraft(send)).toMatchObject({ notice: { why: "storage" } });
    await expect(a.takeBack(task, { ...row("r"), state: "refused" }, remove)).rejects.toThrow("저장");
    expect(send).not.toHaveBeenCalled();
    expect(remove).not.toHaveBeenCalled();
    expect(a.text()).toBe(first);
  } finally {
    locks.mockRestore();
  }
});

test("one window's refused withdrawal cannot discard another window's unanswered copy", async () => {
  const a = await windowOf();
  const b = await windowOf();
  const r = { ...row("q"), state: "refused" as const };
  let refuse: (() => void) | undefined;
  const first = a
    .takeBack(
      task,
      r,
      () =>
        new Promise((_resolve, reject) => {
          refuse = () => reject(new a.RpcError("agents.instruction_changed"));
        }),
    )
    .catch(() => {});
  await vi.waitFor(() => expect(refuse).toBeDefined());
  await b
    .takeBack(task, r, async () => {
      throw new b.RpcError("connection_lost");
    })
    .catch(() => {});
  refuse?.();
  await first;
  expect((await windowOf()).returns(task)).toMatchObject([
    { instruction: "q", text: r.content.type === "text" ? r.content.text : "" },
  ]);
});

test("the submission answer cannot discard a simultaneous withdrawal's recovery copy", async () => {
  const a = await windowOf();
  a.write(first);
  const b = await windowOf();
  let request = "";
  await a.postDraft(async (id) => {
    request = id;
    await b
      .takeBack(task, { ...row(id), state: "refused" }, async () => {
        throw new b.RpcError("connection_lost");
      })
      .catch(() => {});
    return { ...row(id), state: "refused" };
  });
  expect((await windowOf()).returns(task)).toMatchObject([{ instruction: request, text: first }]);
});

test.each([false, true])(
  "a delayed queue action never settles a newer withdrawal, previous backup %s",
  async (previous) => {
    const a = await windowOf();
    const b = await windowOf();
    const refused = { ...row("q"), state: "refused" as const };
    if (previous) a.returning(task, "q", first, undefined, undefined, "old");
    await a.changeInstead(task, "q", async () => {
      await b
        .takeBack(task, refused, async () => {
          throw new b.RpcError("connection_lost");
        })
        .catch(() => {});
    });
    expect((await windowOf()).returns(task)).toMatchObject([{ instruction: "q", text: first }]);
  },
);

test("an older copy of a reservation cannot replace the recovery text of a later version", async () => {
  const a = await windowOf();
  const b = await windowOf();
  const old = { ...row("q"), state: "refused" as const };
  const latest = { ...old, version: 2, content: { type: "text" as const, text: saved, images: ["new"] } };
  await a
    .takeBack(task, latest, async () => {
      await b
        .takeBack(task, old, async () => {
          throw new b.RpcError("agents.instruction_changed");
        })
        .catch(() => {});
      throw new a.RpcError("connection_lost");
    })
    .catch(() => {});
  expect((await windowOf()).returns(task)).toMatchObject([{ instruction: "q", text: saved, images: ["new"] }]);
});

test("reconfirming a permission while Korean input is being composed never sends a second RPC", async () => {
  const a = await windowOf();
  a.write(first);
  const second = vi.fn(async () => row("q"));
  await a.post(submit, a.outgoing(task), "queue", async (_, during) => {
    await during(async () => {
      throw new a.RpcError("agents.folder_trust");
    }).catch(() => {});
    a.composingDrafts.add(task);
    return during(second);
  });
  expect(second).not.toHaveBeenCalled();
  expect(a.text()).toBe(first);
});

test("a queued retry of the same attached draft after reopening consumes that text and image together", async () => {
  const a = await windowOf();
  a.write(first);
  const image = { id: "img", name: "a.png", size: 7, mime: "image/png" };
  a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
  let previous = "";
  await a.postDraft(async (id) => {
    previous = id;
    throw new a.RpcError("connection_lost");
  });
  const b = await windowOf();
  const send = vi.fn(async (id: string) => row(id));
  await b.postDraft(send);
  expect(send).toHaveBeenCalledWith(previous);
  const reopened = await windowOf();
  expect(reopened.text()).toBe("");
  expect(reopened.partsOf(task).images).toEqual([]);
});

test("a failed text cleanup does not leave half of the original image submission", async () => {
  const a = await windowOf();
  a.write(first);
  const image = { id: "photo", name: "a.png", size: 7, mime: "image/png" };
  a.useParts.getState().change(task, (now) => ({ ...now, images: [image] }));
  let request = "";
  const result = await a.postDraft(async (id) => {
    request = id;
    full("devbox.agentDrafts");
    return row(id);
  });
  expect(result).toMatchObject({ notice: { why: "uncertain" } });
  vi.restoreAllMocks();
  const reopened = await windowOf();
  expect(reopened.unknownRequests(task)).toContain(request);
  expect(reopened.text()).toBe(first);
  expect(reopened.partsOf(task).images).toEqual([image]);
});

test("an attachment cleanup that fails leaves the submission number until durable settlement", async () => {
  const a = await windowOf();
  a.write(first);
  const image = { id: "pic", name: "test.png", size: 16, mime: "image/png" };
  a.useParts.getState().change(task, (p) => ({ ...p, images: [image] }));
  let request = "";
  const result = await a.postDraft(async (id) => {
    request = id;
    full("devbox.agentParts");
    return row(id);
  });
  expect(result).toMatchObject({ notice: { why: "uncertain" } });
  vi.restoreAllMocks();
  const b = await windowOf();
  expect(b.partsOf(task).images).toEqual([image]);
  expect(b.unknownRequests(task)).toContain(request);
});

const quote = (id: string, path = "q.txt") => ({
  id,
  text: id,
  note: "",
  atMs: 1,
  masked: 0,
  source: { kind: "file" as const, path },
});

test("a stale quote-only snapshot cannot go out after its quote was removed", async () => {
  const a = await windowOf();
  const note = { ...quote("q"), text: "고른 글" };
  a.useParts.getState().change(task, (p) => ({ ...p, quotes: [note] }));
  const b = await windowOf();
  a.useParts.getState().sent(task, { images: [], quotes: ["q"] });
  const rpc = vi.fn(async (id: string) => row(id));
  await b.postDraft(rpc);
  expect(rpc).not.toHaveBeenCalled();
});

test("adding a quote in the other window during a shared write keeps both selections", async () => {
  const a = await windowOf();
  const b = await windowOf();
  const write = Storage.prototype.setItem;
  let entered = false;
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(function (this: Storage, key, value) {
    if (key === "devbox.agentParts" && !entered) {
      entered = true;
      b.useParts.getState().change(task, (now) => ({ ...now, quotes: [...now.quotes, quote("b")] }));
    }
    write.call(this, key, value);
  });
  a.useParts.getState().change(task, (now) => ({ ...now, quotes: [...now.quotes, quote("a")] }));
  await navigator.locks.request("devbox.agentDrafts", () => {});
  expect(
    (await windowOf())
      .partsOf(task)
      .quotes.map((q) => q.id)
      .sort(),
  ).toEqual(["a", "b"]);
});

test("a quote that cannot be saved must not be submitted from memory alone", async () => {
  const a = await windowOf();
  full("devbox.agentParts");
  a.useParts.getState().change(task, (now) => ({ ...now, quotes: [quote("q")] }));
  const send = vi.fn(async (id: string) => row(id));
  expect(await a.postDraft(send)).toMatchObject({ notice: { why: "storage" } });
  expect(send).not.toHaveBeenCalled();
  expect(a.partsOf(task).quotes).toHaveLength(1);
});

test("plain text with no reply still needs checking after reopening and keeps its original number", async () => {
  const a = await windowOf();
  a.write(first);
  let unknown = "";
  await a.postDraft(async (id) => {
    unknown = id;
    throw new a.RpcError("connection_lost");
  });
  const b = await windowOf();
  expect(b.pendingText(task)).toBe(true);
  expect(b.text()).toBe(first);
  const ids: string[] = [];
  await b.postDraft(async (id) => {
    ids.push(id);
    return row(id);
  });
  expect(ids).toEqual([unknown]);
  expect(b.pendingText(task)).toBe(false);
  expect(b.text()).toBe("");
});

test("concurrently recovered submitted rows do not strip a newer identical attachment edit", async () => {
  const a = await windowOf();
  const original = { ...quote("q", "note.txt"), text: "원문", edit: "one", note: "의견" };
  a.useParts.getState().change(task, (p) => ({ ...p, quotes: [original] }));
  const b = await windowOf();
  await a.postDraft(async (id) => {
    b.useParts.getState().change(task, (p) => ({ ...p, quotes: [{ ...original, edit: "two" }] }));
    return row(id);
  });
  expect((await windowOf()).partsOf(task).quotes[0]?.edit).toBe("two");
});
