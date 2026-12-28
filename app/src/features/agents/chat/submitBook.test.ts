import { act, cleanup, fireEvent, screen } from "@testing-library/react";
import { RpcError } from "../../../rpc/client";
import type { QueuedInstruction } from "../../../rpc/gen/rpc";
import { ProjectWire } from "../../projects/test-wire";
import { useDrafts } from "../detail/drafts";
import { conversation } from "../test-fixtures";
import { feedOf } from "./feed";
import { forgetEnded } from "./forgetEnded";
import { changeInstead, ReturnStorage, takeBack } from "./queueReturns";
import { stopAndSend } from "./stopAndSend";
import {
  dropSubmits,
  forgetWindow,
  known,
  outAs,
  outgoing,
  post,
  returned,
  returning,
  returns,
  settled,
  submission,
} from "./submission";
import { SUBMISSIONS_KEY as key } from "./submitAttempts";
import { releaseStop, textHash, watchStop } from "./submitBook";
import { mountTab } from "./test-tab";
import { sizedList } from "./testing";

const peer = {
  sent: [
    { task: "peer", requestId: "pending", hash: textHash("글"), how: "send", copy: { text: "글" }, unresolved: 1 },
  ],
  back: [{ task: "peer", instruction: "backup", text: "보관한 글", owner: "other" }],
  stops: [{ task: "peer", key: "waiting", hash: "h" }],
};
const item: QueuedInstruction = {
  id: "row",
  content: { type: "text", text: "예약한 글" },
  state: "refused",
  version: 1,
  atMs: 1,
  reason: null,
};
const get = Storage.prototype.getItem;
const stored = () => JSON.parse(get.call(localStorage, key)!);

beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, stamps: {} });
  localStorage.setItem(key, JSON.stringify(peer));
});

afterEach(cleanup);

function failRead(at: number) {
  let reads = 0;
  vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
    if (name === key && (!at || ++reads === at)) throw new Error("read failed");
    return get.call(this, name);
  });
}

function failWrite() {
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
    throw new Error("quota");
  });
}

test.each([1, 2, 3])("an unreadable withdrawal at read %i keeps the other task and a recoverable copy", async (at) => {
  failRead(at);
  const remove = vi.fn(async () => {});
  await takeBack("here", item, remove).catch((error) => expect(error).toBeInstanceOf(ReturnStorage));
  const saved = stored();
  expect(saved.sent).toEqual(peer.sent);
  expect(saved.back).toContainEqual(peer.back[0]);
  expect(saved.stops).toEqual(peer.stops);
  if (at <= 2) expect(remove).not.toHaveBeenCalled();
  if (remove.mock.calls.length && !useDrafts.getState().text.here)
    expect(saved.back).toContainEqual(
      expect.objectContaining({ task: "here", instruction: item.id, text: "예약한 글" }),
    );
});

test("the first read cannot skip the conflict check for a previous withdrawal", async () => {
  returning("here", item.id, "먼저 되돌린 글", undefined, undefined, "original");
  const before = stored();
  failRead(1);
  const remove = vi.fn(async () => {});
  await expect(takeBack("here", item, remove)).rejects.toBeInstanceOf(ReturnStorage);
  expect(remove).not.toHaveBeenCalled();
  expect(stored()).toEqual(before);
});

test("another queue action waits for the recovery record to be readable", async () => {
  failRead(1);
  const change = vi.fn(async () => {});
  await expect(changeInstead("here", item.id, change)).rejects.toBeInstanceOf(ReturnStorage);
  expect(change).not.toHaveBeenCalled();
});

test.each([1, 2])("an interrupt needs a readable and verified receipt at read %i", (at) => {
  failRead(at);
  const stop = watchStop("here", "stamp", "hash");
  expect(stored().sent).toEqual(peer.sent);
  expect(stored().back).toEqual(peer.back);
  expect(stored().stops).toContainEqual(peer.stops[0]);
  expect(stop).toBeUndefined();
});

test("a local recovery on a failed read is merged only after a fresh read", () => {
  failRead(1);
  returning("here", "local", "보관할 글");
  expect(stored()).toEqual(peer);
  expect(returns("here")).toMatchObject([{ instruction: "local", text: "보관할 글" }]);
  returning("here", "next", "새 글");
  forgetWindow();
  expect(returns("here")).toHaveLength(2);
  expect(stored().sent).toEqual(peer.sent);
});

test("a number remembered during a failed read does not replace other tasks", () => {
  failRead(1);
  const first = submission("here", "제출", "queue");
  expect(stored()).toEqual(peer);
  expect(submission("here", "제출", "send")).toEqual(first);
});

test("a failed save uses the original receipt to remember the answer even when a later read fails", () => {
  failRead(2);
  failWrite();
  settled("pending");
  vi.restoreAllMocks();
  expect(outAs("peer", "글")).toBeUndefined();
  expect(stored()).toEqual(peer);
});

test.each(["returned", "settled", "known", "drop", "release"] as const)(
  "a failed read while clearing %s cannot publish a stale local copy",
  (action) => {
    const { requestId } = submission("here", "제출", "queue");
    const stop = watchStop("here", undefined, "hash")!;
    failWrite();
    returning("here", "local", "보관할 글");
    // A different window wrote after our failed save. Its event has not arrived yet.
    localStorage.setItem(
      key,
      JSON.stringify({ ...peer, back: [...peer.back, { task: "new", instruction: "fresh", text: "다른 창" }] }),
    );
    const before = stored();
    failRead(1);
    if (action === "returned") returned("here", "local");
    if (action === "settled") settled(requestId);
    if (action === "known") known("here", [requestId]);
    if (action === "drop") dropSubmits(new Set(["here"]));
    if (action === "release") releaseStop(stop);
    expect(stored()).toEqual(before);
  },
);

test("ending a task cannot forget its only recovery copy after a failed read", () => {
  const only = { ...peer, back: [] };
  localStorage.setItem(key, JSON.stringify(only));
  failRead(1);
  forgetEnded("peer");
  expect(stored()).toEqual(only);
});

test("a refusal after a question cannot retire an older request when the follow-up read fails", async () => {
  useDrafts.getState().set("peer", "글");
  await post({ id: "peer", missed: vi.fn() }, outgoing("peer"), "send", async (_, during) => {
    return during(async () => {
      throw new RpcError("agents.seats_full");
    }).catch((error) => {
      failRead(1);
      throw error;
    });
  });
  expect(stored().sent).toMatchObject([{ requestId: "pending", unresolved: 1, copy: { text: "글" } }]);
});

test("a refused interrupt cannot add an unconfirmed submission to a newer draft on a failed second read", async () => {
  const wire = new ProjectWire();
  const feed = feedOf(wire.client, "peer");
  feed.accept(conversation("peer", { turn: { id: "turn", by: "user", startedMs: 1 } }));
  useDrafts.getState().set("peer", "글");
  vi.spyOn(wire.client, "call").mockImplementation(async (method) => {
    if (method === "agents.interrupt") {
      useDrafts.getState().set("peer", "다른 초안");
      failRead(2);
    }
    throw new RpcError("internal");
  });
  await stopAndSend(wire.client, feed, "turn");
  expect(useDrafts.getState().text.peer).toBe("다른 초안");
  expect(stored().sent).toEqual(peer.sent);
});

test("a blocked reservation edit explains the storage problem and keeps the edited text", async () => {
  sizedList({ width: 800, height: 600, row: 100 });
  const wire = await mountTab({ queue: { paused: "user", direct: null, items: [item] } });
  fireEvent.click(screen.getByRole("button", { name: "고치기" }));
  const field = screen.getByRole("textbox", { name: "예약한 지시" });
  fireEvent.change(field, { target: { value: "고친 글" } });
  failRead(0);
  await act(async () => void fireEvent.click(screen.getByRole("button", { name: "저장" })));
  expect(wire.requests("agents.queue")).toHaveLength(0);
  expect(field).toHaveValue("고친 글");
  expect(screen.getByText(/전송 예약을 확인하지 못했습니다/)).toBeInTheDocument();
});
