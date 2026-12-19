import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { Methods } from "../../rpc/gen/rpc";
import { createQuitPreparation } from "../../shell/quitPreparation";
import { useClosePrompt } from "../documents/closePrompt";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { noteCloseHandler } from "./closeNoteWindow";

const key = { root: "vault", path: "a.md" };
const docs = () => useDocuments.getState();
let stop: () => void;
let daemon: PausedDaemon;
const destroy = vi.fn(async () => {});
const blocked = vi.fn();
const event = () => ({ preventDefault: vi.fn() });
let gate: Promise<void> | undefined;
let gatedMethod: string;
let entered = () => {};
class PausedDaemon extends FakeDocumentsDaemon {
  override async call<M extends keyof Methods>(method: M, params: Methods[M]["params"]): Promise<Methods[M]["result"]> {
    if (method === gatedMethod) {
      entered();
      await gate;
    }
    return super.call(method, params);
  }
}
const turns = async () => {
  for (let i = 0; i < 10; i++) await Promise.resolve();
};
beforeEach(async () => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  gate = undefined;
  gatedMethod = "documents.save";
  entered = () => {};
  daemon = new PausedDaemon();
  daemon.write(key, "disk");
  stop = docs().connect(daemon, { journal: memoryJournal(), windowId: "popout" });
  docs().open(key, { kind: "note" });
  await docs().settled();
});
afterEach(() => {
  stop();
  vi.useRealTimers();
});

test("native close 100ms after input waits for actual latest save, not debounce or Closed", async () => {
  docs().edit(key, "latest note");
  await vi.advanceTimersByTimeAsync(100);
  let release = () => {};
  gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  const close = noteCloseHandler(destroy, blocked);
  const request = event();
  const closing = close(request);
  expect(request.preventDefault).toHaveBeenCalledOnce();
  await turns();
  expect(destroy).not.toHaveBeenCalled();
  expect(daemon.files.get(keyId(key))?.text).toBe("disk");
  release();
  await closing;
  expect(daemon.files.get(keyId(key))?.text).toBe("latest note");
  expect(destroy).toHaveBeenCalledOnce();
  expect(blocked).not.toHaveBeenCalled();
  expect(docs().find(key)).toBeUndefined();
});

test("close while older save is pending persists the later buffer before destruction", async () => {
  let release = () => {};
  gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  docs().edit(key, "first");
  docs().save(key);
  await turns();
  docs().edit(key, "second latest");
  const close = noteCloseHandler(destroy, blocked);
  const closing = close(event());
  await turns();
  expect(destroy).not.toHaveBeenCalled();
  release();
  await closing;
  expect(daemon.of("documents.save").map((row) => row.text)).toEqual(["first", "second latest"]);
  expect(daemon.files.get(keyId(key))?.text).toBe("second latest");
  expect(destroy).toHaveBeenCalledOnce();
});

test.each(["connection_lost", "documents.conflict", "documents.permission_denied"])(
  "failed save %s keeps the latest buffer visible",
  async (code) => {
    docs().edit(key, "must survive");
    daemon.failing.set("documents.save", code);
    await noteCloseHandler(destroy, blocked)(event());
    expect(destroy).not.toHaveBeenCalled();
    expect(blocked).toHaveBeenCalledOnce();
    expect(docs().find(key)?.text).toBe("must survive");
    expect(docs().windowClosing).toBe(false);
  },
);

test("a lease taken by another window cannot silently discard this unsaved buffer", async () => {
  docs().edit(key, "lease lost draft");
  docs().dispatch(docs().find(key)?.id ?? "missing", { type: "leaseLost", reason: "taken" });
  await noteCloseHandler(destroy, blocked)(event());
  expect(destroy).not.toHaveBeenCalled();
  expect(docs().find(key)?.text).toBe("lease lost draft");
  expect(docs().find(key)?.state).toBe("ReadOnly");
});

test("repeated close requests remain prevented while one save is pending", async () => {
  let release = () => {};
  gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  docs().edit(key, "draft");
  const close = noteCloseHandler(destroy, blocked);
  const first = close(event());
  const second = event();
  await close(second);
  expect(second.preventDefault).toHaveBeenCalledOnce();
  expect(destroy).not.toHaveBeenCalled();
  release();
  await first;
  expect(destroy).toHaveBeenCalledOnce();
});

test("native destruction failure restores editing without claiming closure", async () => {
  destroy.mockRejectedValueOnce(new Error("window unavailable"));
  await noteCloseHandler(destroy, blocked)(event());
  await docs().settled();
  expect(blocked).toHaveBeenCalledOnce();
  expect(docs().windowClosing).toBe(false);
  expect(docs().find(key)).toMatchObject({ state: "Clean", text: "disk" });
});

test("a removed store document is not permission to destroy before release effects settle", async () => {
  gatedMethod = "documents.release";
  const reachedRelease = new Promise<void>((resolve) => {
    entered = resolve;
  });
  let release = () => {};
  gate = new Promise<void>((resolve) => {
    release = resolve;
  });
  docs().edit(key, "durable before release");
  const closing = noteCloseHandler(destroy, blocked)(event());
  await reachedRelease;
  expect(docs().find(key)).toBeUndefined();
  expect(destroy).not.toHaveBeenCalled();
  expect(daemon.files.get(keyId(key))?.text).toBe("durable before release");
  release();
  await closing;
  expect(destroy).toHaveBeenCalledOnce();
});

test("the native note popout closes without writing a deleted unedited file", async () => {
  daemon.files.delete(keyId(key));
  daemon.emit("documents.changed", { key, rev: null });
  await noteCloseHandler(destroy, blocked)(event());
  expect(destroy).toHaveBeenCalledOnce();
  expect(blocked).not.toHaveBeenCalled();
  expect(daemon.count("documents.save")).toBe(0);
  expect(daemon.files.has(keyId(key))).toBe(false);
});

test.each(["note", "code"] as const)(
  "app rollback keeps the independent %s destroy frozen until its own failure",
  async (kind) => {
    const keyToClose = kind === "note" ? key : { root: "project:p", path: "fixture.ts" };
    if (kind === "code") {
      daemon.write(keyToClose, "disk");
      docs().open(keyToClose, { kind });
      await docs().settled();
    }
    let reject!: () => void;
    let started!: () => void;
    const destroying = new Promise<void>((resolve) => {
      started = resolve;
    });
    destroy.mockImplementationOnce(
      () =>
        new Promise<void>((_resolve, fail) => {
          reject = () => fail(new Error("destroy failed"));
          started();
        }),
    );
    const closing = noteCloseHandler(destroy, blocked)(event());
    await destroying;
    const ack = vi.fn(async () => {});
    const app = createQuitPreparation(docs(), ack, vi.fn());
    await app.prepare(4);
    expect(ack).toHaveBeenCalledWith(4, false);
    app.cancel(4);
    await docs().settled();
    expect(docs().windowClosing).toBe(true);
    docs().edit(keyToClose, "unapproved");
    expect(docs().find(keyToClose)).toBeUndefined();
    reject();
    await closing;
    await docs().settled();
    expect(docs().windowClosing).toBe(false);
    expect(docs().find(keyToClose)?.text).toBe("disk");
    docs().edit(keyToClose, "resumed");
    expect(docs().find(keyToClose)?.text).toBe("resumed");
  },
);

test("app cancellation cannot abort an independent file close prompt", async () => {
  const code = { root: "project:p", path: "fixture.ts" };
  daemon.write(code, "disk");
  docs().open(code, { kind: "code" });
  await docs().settled();
  docs().edit(code, "draft");
  const closing = noteCloseHandler(destroy, blocked)(event());
  await turns();
  const prompt = useClosePrompt.getState().request;
  expect(prompt).toBeDefined();
  const app = createQuitPreparation(docs(), async () => {}, vi.fn());
  const preparing = app.prepare(4);
  app.cancel(4);
  await preparing;
  expect(useClosePrompt.getState().request).toBe(prompt);
  expect(docs().windowClosing).toBe(true);
  prompt?.answer();
  await closing;
  expect(docs().windowClosing).toBe(false);
  expect(docs().find(code)?.text).toBe("draft");
});
