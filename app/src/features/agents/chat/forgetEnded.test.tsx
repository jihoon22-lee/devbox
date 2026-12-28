import { act, render, waitFor } from "@testing-library/react";
import { RpcProvider } from "../../../rpc/RpcProvider";
import { ProjectWire } from "../../projects/test-wire";
import { AgentDataProvider } from "../AgentData";
import { draftOf, storedEdits, storeEdit, useDrafts } from "../detail/drafts";
import { task } from "../test-fixtures";
import { forgetEnded } from "./forgetEnded";
import { useQueueEdits } from "./queueEditing";
import { forgetWindow, outAs, returning, returns, submission } from "./submission";

beforeEach(() => {
  localStorage.clear();
  useDrafts.setState({ text: {}, marks: {}, revisions: {}, added: {} });
  useQueueEdits.setState({ edits: {} });
  forgetWindow();
});

const kept = () => [localStorage.getItem("devbox.chatSubmits"), localStorage.getItem("devbox.agentDrafts")].join();
const edit = (text: string) => useQueueEdits.getState().set("ended", { instruction: "i", original: "예약한 글", text });

test("of a task that was ended nothing stays if no text of it is left", () => {
  submission("ended", "보낸 글", "send");
  const other = submission("other", "보낸 글", "send");
  edit("예약한 글");
  useDrafts.getState().set("ended", "보낸 글");
  useDrafts.getState().set("ended", "");
  forgetEnded("ended");
  expect(kept()).not.toContain("ended");
  // Neither does this window hold it.
  expect(outAs("ended", "보낸 글")).toBeUndefined();
  expect(useQueueEdits.getState().edits).toEqual({});
  expect(outAs("other", "보낸 글")).toBe(other.requestId);
});

test.each([
  ["a draft", () => useDrafts.getState().set("ended", "쓰던 글")],
  ["a text on its way back", () => returning("ended", "i", "돌려줄 글")],
  ["an edited reservation", () => edit("고친 글")],
])("all that is kept of a task that was ended stays with %s", (_, leave) => {
  submission("ended", "보낸 글", "send");
  leave();
  const before = kept();
  forgetEnded("ended");
  expect(kept()).toBe(before);
  expect(outAs("ended", "보낸 글")).toBeDefined();
});

test("a reservation that was edited in another window stays", () => {
  edit("예약한 글");
  const seen = storedEdits().ended!;
  const changed = { ...seen, text: "저기서 고친 글" };
  // A first write that saw no edit cannot overwrite this one.
  storeEdit("ended", changed);
  expect(storedEdits().ended).toEqual(seen);
  // The other window read the shared revision and goes on writing. This one is not told.
  storeEdit("ended", changed, seen);
  expect(storedEdits().ended).toEqual(changed);
  forgetEnded("ended");
  expect(storedEdits().ended?.text).toBe("저기서 고친 글");
});

test.each(["draft", "edit"])(
  "a transient read failure while checking the shared %s must not forget its number",
  (kind) => {
    const sent = submission("ended", "보낸 글", "send");
    const record =
      kind === "draft"
        ? { text: { ended: "보낸 글" } }
        : { edits: { ended: { instruction: "i", original: "예약한 글", text: "고친 글" } } };
    const key = "devbox.agentDrafts";
    localStorage.setItem(key, JSON.stringify({ state: record, version: 0 }));
    const before = kept();
    const read = Storage.prototype.getItem;
    const fault = vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
      if (name === key) throw new Error("read failed");
      return read.call(this, name);
    });
    try {
      forgetEnded("ended");
    } finally {
      fault.mockRestore();
    }
    expect(kept()).toBe(before);
    expect(outAs("ended", "보낸 글")).toBe(sent.requestId);
  },
);

test("a task is forgotten once the list has it as ended", async () => {
  submission("a", "보낸 글", "send");
  submission("b", "보낸 글", "send");
  returning("c", "i", "돌려줄 글");
  useDrafts.getState().set("d", "쓰던 글");
  const wire = new ProjectWire();
  render(
    <RpcProvider client={wire.client}>
      <AgentDataProvider>{null}</AgentDataProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
  const items = [task("a", "closed"), task("b", "idle"), task("c", "closed"), task("d", "closed")];
  await act(async () => wire.reply("agents.list", { rev: "1", items }));
  await waitFor(() => expect(outAs("a", "보낸 글")).toBeUndefined());
  expect(outAs("b", "보낸 글")).toBeDefined();
  expect(returns("c")).toHaveLength(1);
  expect(draftOf("d").text).toBe("쓰던 글");
});
