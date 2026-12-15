import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test } from "vitest";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { CompareView } from "./CompareView";

const key = { root: "vault", path: "a.md" };
const docs = () => useDocuments.getState();
const doc = () => docs().find(key);
let daemon: FakeDocumentsDaemon;
let stop: () => void;

beforeEach(async () => {
  daemon = new FakeDocumentsDaemon();
  daemon.write(key, "line one\nline two\n");
  stop = docs().connect(daemon, { journal: memoryJournal(), windowId: "main" });
  docs().open(key, { kind: "note" });
  await docs().settled();
  docs().edit(key, "line one\nmine\n");
  docs().dispatch(doc()?.id as string, { type: "journalTick" });
  await docs().settled();
  const rev = daemon.write(key, "line one\ndisk\n");
  act(() => daemon.emit("documents.changed", { key, rev }));
  await docs().settled();
  expect(doc()).toMatchObject({ state: "Conflict", disk: { text: "line one\ndisk\n" } });
});
afterEach(() => {
  cleanup();
  stop();
});

test("[디스크 것] resolves to the disk and drops both journals (AR-F13)", async () => {
  render(<CompareView docKey={key} />);
  expect(screen.getByText("mine")).toBeVisible();
  expect(screen.getByText("disk")).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "디스크 것" }));
  await docs().settled();
  expect(daemon.of("documents.journal_drop")).toEqual([expect.objectContaining({ key, uptoSeq: 1 })]);
  expect(daemon.journals.has(keyId(key))).toBe(false);
  expect(doc()).toMatchObject({ state: "Clean", text: "line one\ndisk\n" });
  docs().close(key);
  await docs().settled();
  docs().open(key, { kind: "note" });
  await docs().settled();
  expect(doc()?.state).toBe("Clean");
});

test("[내 것 유지] saves the buffer over the newer disk", async () => {
  render(<CompareView docKey={key} />);
  await userEvent.click(screen.getByRole("button", { name: "내 것 유지" }));
  await docs().settled();
  expect(daemon.files.get(keyId(key))?.text).toBe("line one\nmine\n");
  expect(doc()?.state).toBe("Clean");
});

const code = { root: "project:p", path: "index.ts" };
async function mergeCode() {
  daemon.write(code, "initial");
  docs().open(code, { kind: "code" });
  await docs().settled();
  docs().edit(code, "mine");
  const rev = daemon.write(code, "disk");
  daemon.emit("documents.changed", { key: code, rev });
  await docs().settled();
  render(<CompareView docKey={code} />);
  await enterMerge();
  return rev;
}
async function enterMerge() {
  await userEvent.click(screen.getByRole("button", { name: "직접 병합" }));
  const box = screen.getByRole("textbox", { name: "병합한 내용" });
  await userEvent.clear(box);
  await userEvent.type(box, "merged");
}
async function saveMerge() {
  await userEvent.click(screen.getByRole("button", { name: "병합한 내용 저장" }));
  await docs().settled();
}

test("the merge button saves a note immediately without a second save", async () => {
  render(<CompareView docKey={key} />);
  await enterMerge();
  await saveMerge();
  expect(daemon.files.get(keyId(key))?.text).toBe("merged");
  expect(daemon.count("documents.save")).toBe(1);
  expect(doc()?.state).toBe("Clean");
});

test("the same button commits code once against the compared version", async () => {
  const rev = await mergeCode();
  await saveMerge();
  expect(daemon.of("documents.save")).toEqual([expect.objectContaining({ baseRev: rev, text: "merged" })]);
  expect(daemon.files.get(keyId(code))?.text).toBe("merged");
  expect(docs().find(code)?.state).toBe("Clean");
});

test("a failed merged code save keeps the edited text and error", async () => {
  await mergeCode();
  daemon.failing.set("documents.save", "documents.too_large");
  await saveMerge();
  expect(docs().find(code)).toMatchObject({ text: "merged", state: "Dirty", error: "documents.too_large" });
  expect(daemon.files.get(keyId(code))?.text).toBe("disk");
});

test("keeping only the original journal cannot close a code tab during a manual merge", async () => {
  await mergeCode();
  let closed = true;
  await act(async () => {
    closed = await docs().closeSafely(code, "keep");
  });
  expect(closed).toBe(false);
  expect(screen.getByRole("textbox", { name: "병합한 내용" })).toHaveValue("merged");
  expect(daemon.count("documents.save")).toBe(0);
});

test("a second write before the save reaches disk returns to comparison with the merged draft", async () => {
  await mergeCode();
  const rev = daemon.write(code, "new revision");
  await saveMerge();
  expect(docs().find(code)).toMatchObject({ text: "merged", state: "Conflict", conflictRev: rev });
  expect(daemon.files.get(keyId(code))?.text).toBe("new revision");
});

test.each(["another edit", "mine"])(
  "a disk update to %s during a merge keeps the new draft for review",
  async (text) => {
    await mergeCode();
    const rev = daemon.write(code, text);
    await act(async () => {
      daemon.emit("documents.changed", { key: code, rev });
      await docs().settled();
    });
    expect(screen.getByRole("textbox", { name: "병합한 내용" })).toHaveValue("merged");
    expect(screen.getByRole("button", { name: "병합한 내용 저장" })).toBeDisabled();
    expect(daemon.count("documents.save")).toBe(0);
    await userEvent.click(screen.getByRole("button", { name: "새 변경 확인" }));
    await saveMerge();
    expect(daemon.of("documents.save")).toEqual([expect.objectContaining({ baseRev: rev, text: "merged" })]);
  },
);

test("switching documents keeps a manual merge with its original document", async () => {
  const b = { root: "vault", path: "b.md" };
  daemon.write(b, "original b");
  docs().open(b, { kind: "note" });
  await docs().settled();
  docs().edit(b, "mine b");
  const rev = daemon.write(b, "disk b");
  daemon.emit("documents.changed", { key: b, rev });
  await docs().settled();
  const view = render(<CompareView docKey={key} />);
  await enterMerge();
  view.rerender(<CompareView docKey={b} />);
  expect(screen.queryByRole("textbox", { name: "병합한 내용" })).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "직접 병합" }));
  expect(screen.getByRole("textbox", { name: "병합한 내용" })).toHaveValue("mine b");
  await userEvent.click(screen.getByRole("button", { name: "병합한 내용 저장" }));
  await docs().settled();
  expect(daemon.files.get(keyId(b))?.text).toBe("mine b");
  view.rerender(<CompareView docKey={key} />);
  expect(screen.getByRole("textbox", { name: "병합한 내용" })).toHaveValue("merged");
  await userEvent.click(screen.getByRole("button", { name: "취소" }));
  expect(screen.queryByRole("textbox", { name: "병합한 내용" })).toBeNull();
  expect(doc()).toMatchObject({ state: "Conflict", text: "line one\nmine\n" });
});
