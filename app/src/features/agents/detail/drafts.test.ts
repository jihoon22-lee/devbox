import { appendLast, composingDrafts, useDrafts } from "./drafts";

test("a returned text goes after the draft unless the draft already ends with it", () => {
  expect(appendLast("", "계속")).toBe("계속");
  expect(appendLast("계속해서 고쳐 줘", "계속")).toBe("계속해서 고쳐 줘\n\n계속");
  expect(appendLast("먼저\n", "계속")).toBe("먼저\n\n계속");
  expect(appendLast("먼저\n\n계속", "계속")).toBe("먼저\n\n계속");
});

const stored = (text: Record<string, string>) => JSON.stringify({ state: { text }, version: 0 });
const storedText = () => JSON.parse(localStorage.getItem("devbox.agentDrafts")!).state.text;
/** Another window wrote the drafts. */
function written(before: Record<string, string>, after: Record<string, string>) {
  localStorage.setItem("devbox.agentDrafts", stored(after));
  window.dispatchEvent(
    new StorageEvent("storage", {
      key: "devbox.agentDrafts",
      oldValue: stored(before),
      newValue: stored(after),
      storageArea: localStorage,
    }),
  );
}

test.each([
  ["the popout", "the main window"],
  ["the main window", "the popout"],
])("text typed in %s stays when %s types for another task", () => {
  useDrafts.setState({ text: {}, revisions: {} });
  written({}, { a: "저기서 쓴 지시" });
  useDrafts.getState().set("b", "여기서 쓴 지시");
  expect(storedText()).toEqual({ a: "저기서 쓴 지시", b: "여기서 쓴 지시" });
});

test("a draft follows the other window unless this window wrote something else", () => {
  useDrafts.setState({ text: { sent: "계속", mine: "여기서 쓴 글" }, revisions: {} });
  const write = vi.spyOn(Storage.prototype, "setItem");
  written({ sent: "계속", mine: "저기 글" }, { sent: "", mine: "저기서 고친 글", fresh: "새 글" });
  expect(useDrafts.getState().text).toEqual({ sent: "", mine: "여기서 쓴 글", fresh: "새 글" });
  // A send that waits for its answer sees that the box changed.
  expect(useDrafts.getState().revisions.sent).toBe(1);
  // Taking over writes nothing back: the other window's drafts would be overwritten with these.
  expect(write).toHaveBeenCalledTimes(1);
  write.mockRestore();
});

test("a draft being composed here is not replaced", () => {
  useDrafts.setState({ text: { a: "지시 ㄱ" }, revisions: {} });
  composingDrafts.add("a");
  written({ a: "지시 ㄱ" }, { a: "" });
  expect(useDrafts.getState().text.a).toBe("지시 ㄱ");
  composingDrafts.delete("a");
  written({ a: "지시 ㄱ" }, { a: "" });
  expect(useDrafts.getState().text.a).toBe("");
});
