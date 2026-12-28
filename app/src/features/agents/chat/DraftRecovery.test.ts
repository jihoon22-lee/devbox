import { RpcError } from "../../../rpc/client";
import { appendQuote, putLast, useDrafts } from "../detail/drafts";
import { dropSubmits, forgetWindow, known, outgoing, post, returns, submission } from "./submission";
import { holding, read, watchStop } from "./submitBook";

const id = "dr";
const key = "devbox.agentDrafts";
const first = "이전 글";
const newer = "다른 창의 글";
const more = "가져온 글";
const saved = () => JSON.parse(localStorage.getItem(key)!).state;

beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.getState().set(id, first);
});
afterEach(forgetWindow);

// The other tab has committed its write. The storage event is still queued.
function elsewhere(value: string) {
  const state = saved();
  state.text[id] = value;
  state.stamps[id] = crypto.randomUUID();
  localStorage.setItem(key, JSON.stringify({ state, version: 0 }));
}

test("a feed that reopens during someone else's composition records the earlier acceptance", async () => {
  let number = "";
  await post({ id, missed: vi.fn() }, outgoing(id), "queue", async ({ requestId }) => {
    number = requestId;
    throw new RpcError("connection_lost");
  });
  const stamp = saved().stamps[id];
  elsewhere(first + "ㅎ");
  localStorage.setItem(key, JSON.stringify({ state: { ...saved(), inputs: { [id]: stamp } }, version: 0 }));
  forgetWindow();
  await useDrafts.persist.rehydrate();
  known(id, [number]);
  expect(saved().inputs[id]).toBe("!" + stamp);
  expect(saved().text[id]).toBe(first + "ㅎ");
});

test("a transient read failure never appends a quote to a stale draft", () => {
  elsewhere(newer);
  let reads = 0;
  const get = Storage.prototype.getItem;
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
    if (name === key && ++reads === 2) throw new Error("read failed");
    return get.call(this, name);
  });
  const result = appendQuote(id, more, () => true);
  vi.restoreAllMocks();
  expect(saved().text[id]).toBe(result === "added" ? newer + "\n" + more : newer);
});

test.each(["connection_lost", "cancelled", "agents.turn_running"] as const)(
  "a newer edit and the previous submission both survive %s",
  async (code) => {
    const result = await post({ id, missed: vi.fn() }, outgoing(id), "queue", async () => {
      elsewhere(newer);
      throw new RpcError(code);
    });
    forgetWindow();
    if (code === "agents.turn_running") {
      expect(saved().text[id]).toBe(newer + "\n\n" + first);
      expect(returns(id)).toEqual([]);
    } else {
      expect(saved().text[id]).toBe(newer);
      expect(result).toMatchObject({ notice: { kept: "listed" } });
      expect(returns(id)).toMatchObject([{ text: first }]);
    }
  },
);

test.each(["connection_lost", "agents.turn_running"] as const)(
  "storage read failure after %s keeps a separate copy",
  async (code) => {
    let number = "";
    await post({ id, missed: vi.fn() }, outgoing(id), "queue", async ({ requestId }) => {
      number = requestId;
      elsewhere(newer);
      const get = Storage.prototype.getItem;
      let failed = false;
      vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
        if (!failed && name === key) {
          failed = true;
          throw new Error("temporarily unreadable");
        }
        return get.call(this, name);
      });
      throw new RpcError(code);
    });
    vi.restoreAllMocks();
    forgetWindow();
    expect(saved().text[id]).toBe(newer);
    expect(returns(id)).toMatchObject([{ text: first, instruction: number }]);
  },
);

test.each(["append", "appendOnce", "putLast"] as const)("an automatic %s uses the latest draft", (method) => {
  elsewhere(newer);
  if (method === "putLast") putLast(id, more);
  else useDrafts.getState()[method](id, more);
  expect(saved().text[id]).toBe(newer + (method === "putLast" ? "\n\n" : "\n") + more);
});

test.each(["append", "appendOnce", "putLast"] as const)(
  "an old acceptance cannot cut the prefix of a peer edit adopted during %s",
  async (method) => {
    const extended = first + "을 고쳤습니다";
    await post({ id, missed: vi.fn() }, outgoing(id), "queue", async ({ requestId, content }) => {
      elsewhere(extended);
      if (method === "putLast") putLast(id, more);
      else useDrafts.getState()[method](id, more);
      return { id: requestId, content, state: "accepted", reason: null, version: 1, atMs: 1 };
    });
    const expected = extended + (method === "putLast" ? "\n\n" : "\n") + more;
    expect(saved().text[id]).toBe(expected);
    expect(useDrafts.getState().text[id]).toBe(expected);
  },
);

test.each(["append", "putLast"] as const)("%s does not reinstate a command cleared in the other window", (method) => {
  const text = "/review 문서";
  useDrafts.getState().write(id, text, { origin: "typed", name: "review" });
  const state = saved();
  state.stamps[id] = crypto.randomUUID();
  state.marks[id] = { origin: "outside" };
  localStorage.setItem(key, JSON.stringify({ state, version: 0 }));
  if (method === "putLast") putLast(id, more);
  else useDrafts.getState().append(id, more);
  expect(saved().marks[id]?.name).toBeUndefined();
  expect(outgoing(id).content.type).toBe("text");
});

test("a queued keystroke cannot replace a later restoration saved under the same lock", async () => {
  let release!: () => void;
  let refuse!: () => void;
  const pending = new Promise<void>((ok) => {
    refuse = ok;
  });
  let held!: Promise<unknown>;
  const posted = post({ id, missed: vi.fn() }, outgoing(id), "queue", async () => {
    held = navigator.locks.request(
      key,
      () =>
        new Promise<void>((ok) => {
          release = ok;
        }),
    );
    await pending;
    throw new RpcError("agents.turn_running");
  });
  await vi.waitFor(() => expect(release).toBeDefined());
  refuse();
  await new Promise((ok) => setTimeout(ok, 0));
  useDrafts.getState().set(id, newer);
  release();
  await held;
  await posted;
  await navigator.locks.request(key, () => {});
  expect(useDrafts.getState().text[id]).toBe(newer + "\n\n" + first);
  expect(saved().text[id]).toBe(newer + "\n\n" + first);
});

test("deleting another task preserves an interrupt that is waiting to submit", () => {
  const stop = watchStop(id, "original", "h")!;
  submission("old", "words", "queue");
  dropSubmits(new Set(["old"]));
  expect(holding(read(), stop)).toBe(true);
  dropSubmits(new Set([id]));
  expect(holding(read(), stop)).toBe(false);
});
