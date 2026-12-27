import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { memoryJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { noteKey } from "./notePaths";
import { OpenError } from "./ReadOnlyBar";

test("retrying the moved note twice still offers its draft", async () => {
  const daemon = new FakeDocumentsDaemon();
  const journal = memoryJournal();
  const from = noteKey("first.md");
  const to = noteKey("second.md");
  const baseRev = daemon.write(from, "disk");
  await journal.put(from, { kind: "draft", seq: 2, baseRev, text: "mine" });
  const docs = useDocuments.getState();
  const stop = docs.connect(daemon, { journal, windowId: "main" });
  try {
    const id = docs.open(from, { kind: "note" });
    await docs.settled();
    expect(docs.find(from)?.state).toBe("Recovering");
    vi.spyOn(journal, "get").mockRejectedValueOnce(new Error("first")).mockRejectedValueOnce(new Error("second"));
    daemon.move(from, to);
    await docs.settled();
    render(<OpenError docKey={to} />);
    for (let attempt = 0; attempt < 2; attempt++) {
      await act(async () => {
        fireEvent.click(screen.getByRole("button", { name: "다시 시도" }));
        await docs.settled();
      });
    }
    expect(docs.find(to)).toMatchObject({ id, state: "Recovering", recovery: { text: "mine" } });
    expect(await journal.get(to)).toMatchObject({ text: "mine" });
  } finally {
    cleanup();
    stop();
  }
});
