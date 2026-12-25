import { draftOf, useDrafts } from "../detail/drafts";
import { contentOf } from "./content";
import {
  forgetWindow,
  intoDraft,
  known,
  outAs,
  returned,
  returning,
  returns,
  settled,
  submission,
  textHash,
} from "./submission";

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {} });
  forgetWindow();
});
afterEach(() => vi.restoreAllMocks());

test("a text without an answer keeps its number and its way", () => {
  const first = submission("a", "계속", "send");
  expect(first.how).toBe("send");
  expect(submission("a", "계속", "queue")).toEqual(first);
  expect(submission("a", "계속 해", "queue").requestId).not.toBe(first.requestId);
  expect(submission("b", "계속", "send").requestId).not.toBe(first.requestId);
  // Both texts of the task are remembered.
  expect(submission("a", "계속", "queue")).toEqual(first);
});

test("an answer forgets its own number only", () => {
  const first = submission("a", "하나", "send");
  const second = submission("a", "둘", "queue");
  settled(second.requestId);
  forgetWindow();
  expect(submission("a", "하나", "queue")).toEqual(first);
  expect(submission("a", "둘", "queue").requestId).not.toBe(second.requestId);
});

test("numbers the daemon has are handed over once", () => {
  const mine = submission("a", "하나", "send");
  expect(known("b", [mine.requestId])).toEqual([]);
  expect(known("a", ["other", mine.requestId])).toEqual([{ requestId: mine.requestId, hash: textHash("하나") }]);
  expect(known("a", [mine.requestId])).toEqual([]);
  expect(submission("a", "하나", "send").requestId).not.toBe(mine.requestId);
});

test("a window opened anew finds its numbers in the storage", () => {
  const first = submission("a", "하나", "send");
  forgetWindow();
  expect(submission("a", "하나", "queue")).toEqual(first);
});

test("a number another window forgot is still known to the one that asked", () => {
  const mine = submission("a", "하나", "send");
  localStorage.clear();
  expect(submission("a", "하나", "queue")).toEqual(mine);
  expect(known("a", [mine.requestId])).toEqual([{ requestId: mine.requestId, hash: textHash("하나") }]);
  expect(known("a", [mine.requestId])).toEqual([]);
});

test("the numbers of the latest 100 tasks are kept, and every text", () => {
  const ids = Array.from({ length: 101 }, (_, at) => `task ${at}`);
  const sent = ids.map((id) => submission(id, "하나", "send").requestId);
  for (const id of ids) returning(id, "i", "돌려줄 글");
  // The first one is among the latest again, the second one is not.
  const again = submission(ids[0]!, "둘", "send").requestId;
  forgetWindow();
  const held = (at: number, text: string) => outAs(ids[at]!, text);
  expect([held(0, "둘"), held(1, "하나"), held(2, "하나"), held(100, "하나")]).toEqual([
    again,
    undefined,
    sent[2],
    sent[100],
  ]);
  expect(ids.filter((id) => returns(id).length === 1)).toEqual(ids);
});

test("a text on its way back to the draft is taken once", () => {
  returning("a", "i1", "돌려줄 글");
  returning("a", "i2", "둘째");
  expect(returns("a")).toEqual([
    { instruction: "i1", text: "돌려줄 글" },
    { instruction: "i2", text: "둘째" },
  ]);
  expect(returns("b")).toEqual([]);
  expect(returned("a", "i1")).toEqual({ text: "돌려줄 글" });
  expect(returned("a", "i1")).toBeUndefined();
  expect(returns("a")).toEqual([{ instruction: "i2", text: "둘째" }]);
});

test("a command on its way back keeps its name", () => {
  returning("a", "i1", "/review a", "review");
  expect(returns("a")).toEqual([{ instruction: "i1", text: "/review a", command: "review" }]);
  expect(returned("a", "i1")).toEqual({ text: "/review a", command: "review" });
});

test("a command goes back into an empty draft as a command, and behind a written one as text", () => {
  intoDraft("a", "/review a", "review");
  expect(contentOf(draftOf("a"))).toEqual({ type: "command", name: "review", args: "a" });
  for (const [task, written] of [
    ["b", "먼저 쓰던 글"],
    ["c", "/usage 12%"],
  ] as const) {
    useDrafts.getState().set(task, written);
    intoDraft(task, "/review a", "review");
    expect(draftOf(task)).toMatchObject({ text: `${written}\n\n/review a`, command: undefined });
  }
});

test("a text with a stroke in front goes back as a text", () => {
  intoDraft("a", "/review a");
  // Not typed here: a list of commands that comes later must not make a command of it.
  expect(draftOf("a")).toMatchObject({ text: "/review a", command: undefined, origin: "outside" });
  useDrafts.getState().set("b", "/usage 12%");
  useDrafts.getState().set("b", " \n");
  intoDraft("b", "글");
  expect(draftOf("b").text).toBe("글");
});

test("a full or broken storage still remembers in this window", () => {
  localStorage.setItem("devbox.chatSubmits", "{broken");
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  const first = submission("a", "글", "send");
  expect(submission("a", "글", "queue")).toEqual(first);
  settled(first.requestId);
  expect(submission("a", "글", "queue").requestId).not.toBe(first.requestId);
});
