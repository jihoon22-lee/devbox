import { forgetWindow, known, returned, returning, returns, settled, submission, textHash } from "./submission";

beforeEach(() => {
  localStorage.clear();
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

test("a text on its way back to the draft is taken once", () => {
  returning("a", "i1", "돌려줄 글");
  returning("a", "i2", "둘째");
  expect(returns("a")).toEqual([
    { instruction: "i1", text: "돌려줄 글" },
    { instruction: "i2", text: "둘째" },
  ]);
  expect(returns("b")).toEqual([]);
  expect(returned("a", "i1")).toBe("돌려줄 글");
  expect(returned("a", "i1")).toBeUndefined();
  expect(returns("a")).toEqual([{ instruction: "i2", text: "둘째" }]);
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
