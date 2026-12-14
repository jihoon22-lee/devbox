import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { noteCloseHandler } from "../notes/closeNoteWindow";
import { chooseDocumentClose, useClosePrompt } from "./closePrompt";
import { DocumentCloseDialog } from "./DocumentCloseDialog";
import { closedDoc } from "./machine";
import { keyId, memoryJournal } from "./offlineJournal";
import { useDocuments } from "./store";
import { FakeDocumentsDaemon } from "./test-daemon";

afterEach(() => {
  useClosePrompt.getState().request?.answer();
  cleanup();
});
test("code close choice is explicit and cancellation leaves no pending prompt", async () => {
  render(<DocumentCloseDialog />);
  const doc = {
    ...closedDoc("d", { root: "project:p", path: "file.ts" }, { kind: "code" }),
    state: "Dirty" as const,
    leaseId: "lease",
    text: "draft",
    editSeq: 1,
  };
  let choice!: ReturnType<typeof chooseDocumentClose>;
  act(() => {
    choice = chooseDocumentClose([doc], new AbortController().signal);
  });
  expect(screen.getByRole("dialog")).toHaveTextContent("file.ts");
  fireEvent.click(screen.getByRole("button", { name: "초안 유지" }));
  expect(await choice).toEqual({ d: "keep" });
  const aborted = new AbortController();
  act(() => {
    choice = chooseDocumentClose([doc], aborted.signal);
  });
  act(() => aborted.abort());
  expect(await choice).toBeUndefined();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("the note popout requires an explicit decision to recreate a deleted draft", async () => {
  const key = { root: "vault", path: "edited.md" };
  const daemon = new FakeDocumentsDaemon();
  daemon.write(key, "disk");
  const docs = useDocuments.getState();
  const disconnect = docs.connect(daemon, { journal: memoryJournal(), windowId: "popout" });
  const destroy = vi.fn(async () => {});
  const blocked = vi.fn();
  const close = noteCloseHandler(destroy, blocked);
  try {
    docs.open(key, { kind: "note" });
    await docs.settled();
    docs.edit(key, "draft");
    daemon.files.delete(keyId(key));
    daemon.emit("documents.changed", { key, rev: null });
    render(<DocumentCloseDialog />);
    let closing!: Promise<void>;
    const attempt = async () => {
      await act(async () => {
        closing = close({ preventDefault: vi.fn() });
        await docs.settled();
      });
      expect(screen.getByRole("dialog")).toHaveTextContent("edited.md");
      expect(daemon.count("documents.save")).toBe(0);
      expect(destroy).not.toHaveBeenCalled();
    };
    await attempt();
    fireEvent.click(screen.getByRole("button", { name: "취소" }));
    await closing;
    expect(docs.find(key)?.text).toBe("draft");
    await attempt();
    fireEvent.click(screen.getByRole("button", { name: "다시 만들기" }));
    await closing;
    expect(daemon.files.get(keyId(key))?.text).toBe("draft");
    expect(destroy).toHaveBeenCalledOnce();
  } finally {
    disconnect();
  }
});
