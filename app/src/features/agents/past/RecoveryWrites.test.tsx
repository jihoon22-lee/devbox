import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { QueuedInstruction } from "../../../rpc/gen/rpc";
import { ProjectWire } from "../../projects/test-wire";
import { partsOf, useParts } from "../chat/parts/parts";
import { restore, takeBack } from "../chat/queueReturns";
import { forgetWindow, returns } from "../chat/submission";
import { moveOf, reserveMove, storeEdit, useDrafts } from "../detail/drafts";
import { conversation, task } from "../test-fixtures";
import { RecoverQuotes, receiveMove, useMoves } from "./MoveNotices";
import { RecoverMove } from "./RecoverMove";

const id = "returning";
const key = "devbox.agentDrafts";
const local = "먼저 쓴 글";
const peer = "다른 창의 새 글";
const copy = { text: "전송 예약", owner: "this-move" };
const saved = () => JSON.parse(localStorage.getItem(key)!).state;

beforeEach(() => {
  localStorage.clear();
  forgetWindow();
  useDrafts.setState({ text: {}, stamps: {}, moves: {}, revisions: {}, marks: {}, added: {} });
  useDrafts.getState().set(id, local);
  useParts.setState({ parts: {} });
});
afterEach(() => {
  vi.restoreAllMocks();
  cleanup();
  useMoves.setState({ notices: [] });
});

// A storage event from the second window is still waiting to be delivered.
function elsewhere() {
  const state = saved();
  state.text[id] = peer;
  state.stamps[id] = crypto.randomUUID();
  localStorage.setItem(key, JSON.stringify({ state, version: 0 }));
}
function interrupt(after = 0) {
  const read = Storage.prototype.getItem;
  return vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, name) {
    if (name === key && after-- === 0) throw new Error("unavailable");
    return read.call(this, name);
  });
}

test.each(["append", "appendOnce"] as const)("an unreadable draft cannot be replaced by %s", (method) => {
  elsewhere();
  const fault = interrupt();
  useDrafts.getState()[method](id, copy.text);
  fault.mockRestore();
  expect(saved().text[id]).toBe(peer);
});

test.each([true, false])("withdrawal retains the row if the draft cannot be read (peer: %s)", async (changed) => {
  const row: QueuedInstruction = {
    id: "withdrawn",
    state: "queued",
    reason: null,
    version: 3,
    atMs: 1,
    content: { type: "text", text: copy.text, images: ["one"] },
  };
  const change = async () => {
    if (changed) elsewhere();
    interrupt();
  };
  const result = takeBack(id, row, change);
  await expect(result).rejects.toThrow("결과 확인 필요");
  vi.restoreAllMocks();
  const latest = changed ? peer : local;
  expect(saved().text[id]).toBe(latest);
  expect(partsOf(id).images).toEqual([]);
  forgetWindow();
  const back = returns(id);
  expect(back).toMatchObject([{ text: copy.text, images: ["one"] }]);
  expect(await restore(id, row.id, back[0])).toBe(true);
  expect(saved().text[id]).toBe(latest + "\n\n" + copy.text);
  expect(returns(id)).toHaveLength(0);
  expect(partsOf(id).images.map((image) => image.id)).toEqual(["one"]);
});

test("a failed read when recovering a terminal draft keeps the move available", async () => {
  expect(reserveMove(id, copy)).toBe(true);
  elsewhere();
  render(<RecoverMove id={id} terminal />);
  fireEvent.click(screen.getByText(/결과 확인 필요/));
  const insert = screen.getByRole("button", { name: "터미널 초안에 넣기" });
  const fault = interrupt(1); // The ownership read succeeds first.
  fireEvent.click(insert);
  fault.mockRestore();
  expect(saved().text[id]).toBe(peer);
  expect(moveOf(id)).toEqual(copy);
  expect(await screen.findByRole("alert")).toHaveTextContent("저장 상태");
  fireEvent.click(insert);
  expect(saved().text[id]).toBe(peer + "\n\n" + copy.text);
  expect(moveOf(id)).toBeUndefined();
});

test("a terminal handover cannot overwrite the other window after a one-off read error", async () => {
  const wire = new ProjectWire();
  expect(reserveMove(id, copy)).toBe(true);
  elsewhere();
  const fault = interrupt(); // One snapshot covers the edits, move ownership and draft.
  await receiveMove(
    wire.client,
    conversation(id),
    { task: task(id), withdrawn: [{ type: "text", text: copy.text }] },
    copy,
  );
  fault.mockRestore();
  expect(saved().text[id]).toBe(peer);
  expect(moveOf(id)).toEqual(copy);
});

test("a late picture and a changed edit remain visible after the first read fails", async () => {
  const wire = new ProjectWire();
  const text = "확인 뒤 다른 창에서 고친 글";
  storeEdit(id, { instruction: "r", original: "먼저", text });
  useParts.getState().change(id, (now) => ({
    ...now,
    images: [{ id: "late", name: "one", mime: "image/png", size: 1 }],
  }));
  const fault = interrupt();
  await receiveMove(wire.client, conversation(id), { task: task(id), withdrawn: [] });
  expect(fault.mock.results.some((result) => result.type === "throw")).toBe(true);
  fault.mockRestore();
  expect(useMoves.getState().notices).toMatchObject([{ id, extra: text, images: 1 }]);
  expect(saved().edits[id].text).toBe(text);
});

test("a failed draft read leaves the quote available for another try", async () => {
  useParts.getState().change(id, (now) => ({
    ...now,
    quotes: [{ id: "q", source: { kind: "file", path: "a" }, text: "인용문", note: "", masked: 0, atMs: 1 }],
  }));
  elsewhere();
  render(<RecoverQuotes id={id} closed={false} />);
  const insert = screen.getByRole("button", { name: "인용을 터미널 초안에 넣기" });
  const fault = interrupt();
  fireEvent.click(insert);
  fault.mockRestore();
  expect(saved().text[id]).toBe(peer);
  expect(partsOf(id).quotes).toHaveLength(1);
  expect(await screen.findByRole("alert")).toHaveTextContent("인용은 그대로");
  fireEvent.click(insert);
  expect(saved().text[id]).toContain(peer);
  expect(saved().text[id]).toContain("인용문");
  expect(partsOf(id).quotes).toHaveLength(0);
});
