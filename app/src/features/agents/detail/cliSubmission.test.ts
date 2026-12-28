import { beforeEach, expect, test, vi } from "vitest";
import { ProjectWire } from "../../projects/test-wire";

const name = "devbox.agentDrafts";
const task = "one";
const text = "초안";
const state = () => JSON.parse(localStorage.getItem(name)!).state;

// Isolate the memory stores of two windows and delay their storage notifications.
// Only the shared lock and the durable value can coordinate these submissions.
async function otherWindow() {
  vi.resetModules();
  const listeners = vi.spyOn(window, "addEventListener");
  const drafts = await import("./drafts");
  const { prepareCli } = await import("./cliSubmission");
  for (const [event, handler] of listeners.mock.calls)
    if (event === "storage") window.removeEventListener(event, handler);
  listeners.mockRestore();
  const { client } = new ProjectWire();
  client.daemonId = "first";
  return { ...drafts, prepareCli: prepareCli.bind(null, client) };
}

beforeEach(() => localStorage.clear());

test("two isolated windows racing on a stamped draft get one send and one check with the same number", async () => {
  const a = await otherWindow();
  a.useDrafts.getState().set(task, text);
  const b = await otherWindow();
  const stamp = a.stampOf(task);
  expect(b.stampOf(task)).toBe(stamp);
  let release!: () => void;
  const held = navigator.locks.request(
    name,
    () =>
      new Promise<void>((done) => {
        release = done;
      }),
  );
  const first = a.prepareCli(task, text);
  const second = b.prepareCli(task, text);
  expect(state().cliAttempts).toBeUndefined();
  release();
  await held;
  const answers = await Promise.all([first, second]);
  expect(answers.map((answer) => answer?.action).sort()).toEqual(["send", "verify"]);
  expect(answers.map((answer) => answer?.requestId)).toEqual([stamp, stamp]);
  const restarted = await otherWindow();
  expect(await restarted.prepareCli(task, text)).toMatchObject({ action: "verify", requestId: stamp });
});

test("a storage read failure or a denied lock cannot authorize a CLI attempt", async () => {
  const a = await otherWindow();
  a.useDrafts.getState().set(task, text);
  vi.spyOn(Storage.prototype, "getItem").mockImplementationOnce(() => {
    throw new Error("unavailable");
  });
  expect(await a.prepareCli(task, text)).toBeUndefined();
  vi.spyOn(navigator.locks, "request").mockRejectedValueOnce(new Error("unavailable"));
  expect(await a.prepareCli(task, text)).toBeUndefined();
  expect(state().cliAttempts).toBeUndefined();
  expect(state().text[task]).toBe(text);
});

test("a send waiting for a lock cannot submit a later identical edit", async () => {
  const a = await otherWindow();
  const { set } = a.useDrafts.getState();
  set(task, text);
  let release!: () => void;
  const held = navigator.locks.request(
    name,
    () =>
      new Promise<void>((done) => {
        release = done;
      }),
  );
  const first = a.prepareCli(task, text);
  set(task, "다른 글");
  set(task, text);
  const stamp = a.stampOf(task);
  release();
  await held;
  expect(await first).toBeUndefined();
  expect(await a.prepareCli(task, text)).toMatchObject({ action: "send", requestId: stamp });
});

test("unresolved terminal attempts are tied to live drafts even beyond a hundred tasks", async () => {
  const a = await otherWindow();
  for (let i = 0; i < 105; i++) {
    const id = String(i);
    a.useDrafts.getState().set(id, text);
    expect((await a.prepareCli(id, text))?.action).toBe("send");
  }
  const stamp = a.stampOf("0");
  const b = await otherWindow();
  expect(await b.prepareCli("0", text)).toMatchObject({ action: "verify", requestId: stamp });
  b.dropDrafts(new Set(["1"]));
  expect(Object.keys(state().cliAttempts)).toHaveLength(104);
  expect(state().cliAttempts["0"]).toBe(stamp);
});

test("a late acknowledgement cannot trim an appended draft already sent from another window", async () => {
  const a = await otherWindow();
  a.useDrafts.getState().set(task, text);
  const first = (await a.prepareCli(task, text))!;
  a.useDrafts.getState().append(task, "인용");
  const full = a.draftOf(task).text;
  const b = await otherWindow();
  const second = (await b.prepareCli(task, full))!;
  expect(second.action).toBe("send");
  expect(a.useDrafts.getState().cliAttempts?.[task]).toBeUndefined();
  await navigator.locks.request(name, () => a.takeSent(task, text, first.version, first.requestId));
  expect(state().text[task]).toBe(full);
  expect(a.draftOf(task).text).toBe(full);
  expect(state().stamps[task]).toBe(second.requestId);
  expect(state().cliAttempts[task]).toBe(second.requestId);
});

test("cancelling a composition cannot resurrect an instruction already settled by another window", async () => {
  const a = await otherWindow();
  a.useDrafts.getState().set(task, text);
  const original = { text, stamp: a.stampOf(task) };
  const b = await otherWindow();
  const sent = (await b.prepareCli(task, text))!;
  await navigator.locks.request(name, () => b.takeSent(task, text, sent.version, sent.requestId));
  expect(state().text[task]).toBeUndefined();
  // A has not received the storage event yet.
  const { compose } = a.useDrafts.getState();
  compose(task, text + "ㄱ", original);
  compose(task, text, original);
  expect(await a.prepareCli(task, text)).toBeUndefined();
  expect(state().text[task]).toBeUndefined();
});
