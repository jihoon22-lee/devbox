import { useDrafts } from "./drafts";
import { quoteForPrompt } from "./quote";
import { dropSeen, useSeen } from "./seen";

beforeEach(() => {
  useDrafts.setState({ text: {} });
  useSeen.setState({ entries: {} });
});
afterEach(() => vi.restoreAllMocks());
test("draft hydration rejects malformed values; storage access failure retains editable memory", async () => {
  localStorage.setItem("devbox.agentDrafts", JSON.stringify({ state: { text: { good: "안녕", bad: 5 } }, version: 0 }));
  await useDrafts.persist.rehydrate();
  expect(useDrafts.getState().text).toEqual({ good: "안녕" });
  vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("unavailable");
  });
  useDrafts.getState().set("good", "초안");
  useDrafts.getState().append("good", "인용");
  expect(useDrafts.getState().text.good).toBe("초안\n인용");
});
test("seen hydration accepts only paired keys and content digests, discarding legacy count-only marks", async () => {
  const digest = `sha256:${"0".repeat(64)}`;
  localStorage.setItem(
    "devbox.agentSeen",
    JSON.stringify({
      state: { entries: { '["a","x"]': digest, '["a","y"]': "random", '["a","z"]': "modified:1:2", wrong: digest } },
      version: 0,
    }),
  );
  await useSeen.persist.rehydrate();
  expect(useSeen.getState().entries).toEqual({ '["a","x"]': digest });
});
test("forgetting a task preserves unsaved marks in this window and newer marks in storage", () => {
  const first = `sha256:${"0".repeat(64)}`;
  const newer = `sha256:${"1".repeat(64)}`;
  const { mark, unmark, isSeen } = useSeen.getState();
  mark("gone", "x", first);
  mark("kept", "y", first);
  mark("local", "removed", first);
  const saved = JSON.parse(localStorage.getItem("devbox.agentSeen")!);
  saved.state.entries['["kept","y"]'] = newer;
  localStorage.setItem("devbox.agentSeen", JSON.stringify(saved));
  const failed = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("full");
  });
  mark("local", "z", newer);
  unmark("local", "removed");
  expect(isSeen("local", "z", newer)).toBe(true);
  dropSeen(new Set(["gone"]));
  expect(isSeen("local", "z", newer)).toBe(true);
  expect(isSeen("local", "removed", first)).toBe(false);
  expect(isSeen("kept", "y", newer)).toBe(true);
  expect(isSeen("gone", "x", first)).toBe(false);
  failed.mockRestore();
  dropSeen(new Set(["gone"]));
  expect(isSeen("local", "z", newer)).toBe(true);
  expect(isSeen("local", "removed", first)).toBe(false);
  const entries = JSON.parse(localStorage.getItem("devbox.agentSeen")!).state.entries;
  expect(entries['["kept","y"]']).toBe(newer);
  expect(entries['["gone","x"]']).toBeUndefined();
});

test("quotes use side/range and a fence longer than code content", () => {
  expect(quoteForPrompt("a.txt", { side: "new", from: 2, to: 3, text: "```\ncontent" })).toBe(
    "`a.txt` L2-3:\n````\n```\ncontent\n````\n",
  );
});
