import { isolateHistory } from "@codemirror/commands";
import { EditorView } from "@codemirror/view";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterAll, afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";
import type { RewriteRequest } from "../../rpc/gen/rpc";
import { EditorHost } from "../documents/EditorHost";
import { keyId, memoryJournal } from "../documents/offlineJournal";
import { fullText } from "../documents/outsideText";
import { useDocuments } from "../documents/store";
import { FakeDocumentsDaemon } from "../documents/test-daemon";
import { editLayer } from "./editor";
import { noteLanguage } from "./markdown/language";
import { openNotePopout } from "./openNoteWindow";
import { applyEdits, listenRewrites } from "./rewrite";

const key = { root: "vault", path: "b.md" };
const docs = () => useDocuments.getState();
const doc = () => docs().find(key);
let daemon: FakeDocumentsDaemon;
let stops: (() => void)[] = [];
const disk = () => daemon.files.get(keyId(key))?.text;
const replies = () => daemon.of("notes.rewrite_reply");
async function advance(ms: number) {
  await vi.advanceTimersByTimeAsync(ms);
  await docs().settled();
}

const geometry = ["getClientRects", "getBoundingClientRect"] as const;
const saved = geometry.map((name) => Object.getOwnPropertyDescriptor(Range.prototype, name));
beforeAll(() => {
  Object.defineProperties(Range.prototype, {
    getClientRects: { configurable: true, value: () => [] },
    getBoundingClientRect: { configurable: true, value: () => new DOMRect() },
  });
});
afterAll(() => {
  geometry.forEach((name, i) => {
    const original = saved[i];
    if (original) Object.defineProperty(Range.prototype, name, original);
    else Reflect.deleteProperty(Range.prototype, name);
  });
});
beforeEach(async () => {
  vi.useFakeTimers();
  daemon = new FakeDocumentsDaemon();
  daemon.write(key, "see [[a]]");
  stops = [docs().connect(daemon, { journal: memoryJournal(), windowId: "main" }), listenRewrites(daemon)];
  docs().open(key, { kind: "note" });
  await docs().settled();
});
afterEach(() => {
  cleanup();
  for (const stop of stops) stop();
  vi.useRealTimers();
});

/** An unsaved edit journaled as seq 1 (the 1 s autosave has not run yet). */
async function dirtyJournaled(text: string) {
  docs().edit(key, text);
  await advance(300);
  expect(doc()).toMatchObject({ state: "Dirty", editSeq: 1, journalSeq: 1 });
}
const request = (patch: Partial<RewriteRequest> = {}): RewriteRequest => ({
  opId: "op1",
  key,
  leaseId: doc()?.leaseId as string,
  journalSeq: 1,
  edits: [{ fromUtf16: 6, toUtf16: 7, text: "z/a2" }],
  ...patch,
});

test("edits apply from the end so earlier offsets stay valid, and bad edits are refused", () => {
  const text = "한글 😀 [[a]] [[a]]";
  const edits = [
    { fromUtf16: 8, toUtf16: 9, text: "b" },
    { fromUtf16: 14, toUtf16: 15, text: "c" },
  ];
  expect(applyEdits(text, edits)).toBe("한글 😀 [[b]] [[c]]");
  expect(applyEdits(text, [{ fromUtf16: 3, toUtf16: 99, text: "" }])).toBeNull();
  expect(
    applyEdits(text, [
      { fromUtf16: 2, toUtf16: 6, text: "" },
      { fromUtf16: 4, toUtf16: 8, text: "" },
    ]),
  ).toBeNull();
});

test("the lease holder applies the edits to its buffer and editor, saves, then replies applied", async () => {
  render(<EditorHost docKey={key} />);
  const view = EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" })) as EditorView;
  await dirtyJournaled("see [[a]] draft");
  act(() => daemon.emit("notes.rewrite_request", request()));
  await advance(0);
  expect(disk()).toBe("see [[z/a2]] draft");
  expect(replies()).toEqual([{ opId: "op1", key, applied: true }]);
  expect(view.state.doc.toString()).toBe("see [[z/a2]] draft");
  // The next keystroke continues from the rewritten text instead of bringing the old link back.
  act(() =>
    view.dispatch({
      changes: { from: view.state.doc.length, insert: "!" },
      userEvent: "input.type",
      annotations: isolateHistory.of("full"),
    }),
  );
  expect(doc()?.text).toBe("see [[z/a2]] draft!");
});

test("a buffer that moved past the journaled seq answers not applied and keeps the buffer", async () => {
  await dirtyJournaled("see [[a]] draft");
  docs().edit(key, "see [[a]] draft 2");
  act(() => daemon.emit("notes.rewrite_request", request()));
  await advance(0);
  expect(replies()).toEqual([{ opId: "op1", key, applied: false, declinedLeaseId: doc()?.leaseId }]);
  expect(doc()?.text).toBe("see [[a]] draft 2");
  expect(daemon.count("documents.save")).toBe(0);
});

test("a rewrite keeps the exact insertion point among repeated lines during composition", async () => {
  const before = "가\n가\n가\n[[Old]]";
  await dirtyJournaled(before);
  render(<EditorHost docKey={key} layer={editLayer} languageSupport={noteLanguage} />);
  await act(() => advance(0));
  const view = EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" }))!;
  act(() => {
    view.dispatch({ selection: { anchor: 3 } });
    view.contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    daemon.emit(
      "notes.rewrite_request",
      request({
        edits: [
          { fromUtf16: 0, toUtf16: 0, text: "가\n" },
          { fromUtf16: 8, toUtf16: 11, text: "New" },
        ],
      }),
    );
    view.dispatch({
      changes: { from: 2, to: 3, insert: "각" },
      selection: { anchor: 3 },
      userEvent: "input.type.compose",
    });
  });
  const after = "가\n가\n각\n가\n[[New]]";
  expect(fullText(view.state)).toBe(after);
  expect(doc()?.text).toBe(after);
  act(() => {
    view.contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
  });
  await act(() => advance(1500));
  expect(view.state.doc.toString()).toBe(after);
  expect(disk()).toBe(after);
});

test.each([false, true])(
  "an ambiguous rewrite waits and rechecks the journal after composition (typed: %s)",
  async (typed) => {
    const side = "가\n".repeat(4100);
    const left = "[[Old]]\n" + side;
    const before = left + "가\n" + side + "[[Old]]";
    const next = "가\n" + before.replaceAll("Old", "New");
    await dirtyJournaled(before);
    render(<EditorHost docKey={key} layer={editLayer} languageSupport={noteLanguage} />);
    await act(() => advance(0));
    const view = EditorView.findFromDOM(screen.getByRole("textbox", { name: "문서 편집기" }))!;
    act(() => {
      view.dispatch({ selection: { anchor: left.length + 1 } });
      view.contentDOM.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
      daemon.emit("notes.rewrite_request", request({ edits: [{ fromUtf16: 0, toUtf16: before.length, text: next }] }));
    });
    expect(doc()?.text === before).toBe(true);
    expect(daemon.count("documents.save")).toBe(0);
    act(() => {
      if (typed)
        view.dispatch({
          changes: { from: left.length, to: left.length + 1, insert: "각" },
          userEvent: "input.type.compose",
        });
      view.contentDOM.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true }));
    });
    await act(() => advance(1500));
    const wanted = typed ? left + "각\n" + side + "[[Old]]" : next;
    expect(replies()).toMatchObject([{ applied: !typed }]);
    expect(view.state.doc.toString() === wanted && disk() === wanted).toBe(true);
  },
);

test("another window's lease gets no reply from this window", async () => {
  await dirtyJournaled("see [[a]] draft");
  act(() => daemon.emit("notes.rewrite_request", request({ leaseId: "someone-else" })));
  await advance(0);
  expect(replies()).toEqual([]);
  expect(doc()?.text).toBe("see [[a]] draft");
});

test("a save that ends in a conflict answers not applied and never overwrites the disk", async () => {
  await dirtyJournaled("see [[a]] draft");
  daemon.write(key, "changed outside");
  const rewrite = request();
  act(() => daemon.emit("notes.rewrite_request", rewrite));
  await advance(0);
  expect(doc()?.state).toBe("Conflict");
  // A lost reply and replay after the failed save must not turn it into
  // a definitive pre-edit refusal.
  act(() => daemon.emit("notes.rewrite_request", rewrite));
  await advance(0);
  expect(disk()).toBe("changed outside");
  expect(replies()).toEqual([{ opId: "op1", key, applied: false }]);
});

test("an append edit (not a rename) is handled the same way", async () => {
  await dirtyJournaled("see [[a]] draft");
  act(() =>
    daemon.emit(
      "notes.rewrite_request",
      request({ opId: "append1", edits: [{ fromUtf16: 15, toUtf16: 15, text: "\n- 09:05 hi" }] }),
    ),
  );
  await advance(0);
  expect(disk()).toBe("see [[a]] draft\n- 09:05 hi");
  expect(replies()).toEqual([{ opId: "append1", key, applied: true }]);
});

test("response rewrite refuses serialized CRLF and BOM overflow before changing the dirty buffer", async () => {
  await dirtyJournaled("see [[a]] draft");
  const current = doc();
  if (!current) throw new Error("open fixture");
  useDocuments.setState((state) => ({ docs: { ...state.docs, [current.id]: { ...current, eol: "crlf", bom: true } } }));
  const append = "x\n".repeat(700_000);
  expect(new TextEncoder().encode(append).length).toBeLessThan(2 * 1024 * 1024);
  act(() =>
    daemon.emit(
      "notes.rewrite_request",
      request({ edits: [{ fromUtf16: current.text.length, toUtf16: current.text.length, text: append }] }),
    ),
  );
  await advance(0);
  expect(doc()?.text).toBe("see [[a]] draft");
  expect(disk()).toBe("see [[a]]");
  expect(replies()).toEqual([{ opId: "op1", key, applied: false, declinedLeaseId: doc()?.leaseId }]);
});

test("a duplicate response rewrite cannot apply the same append twice", async () => {
  await dirtyJournaled("see [[a]] draft");
  const end = doc()?.text.length ?? 0;
  const append = request({ edits: [{ fromUtf16: end, toUtf16: end, text: "\nresponse-once" }] });
  act(() => {
    daemon.emit("notes.rewrite_request", append);
    daemon.emit("notes.rewrite_request", append);
  });
  await advance(0);
  expect(replies()).toEqual([{ opId: "op1", key, applied: true }]);
  expect(disk()?.match(/response-once/g)).toHaveLength(1);
  expect(doc()?.text.match(/response-once/g)).toHaveLength(1);
});

test("a rewrite cannot claim success for a note frozen for handoff", async () => {
  vi.spyOn(window, "open").mockReturnValue(null);
  await dirtyJournaled("see [[a]] draft");
  const rewrite = request();
  const handingOff = openNotePopout(key.path);
  daemon.emit("notes.rewrite_request", rewrite);
  await handingOff;
  expect(replies()).toEqual([{ opId: "op1", key, applied: false, declinedLeaseId: rewrite.leaseId }]);
  expect(disk()).toBe("see [[a]] draft");
});

test("a rewrite during window close is refused and the journal keeps the typing when the save fails", async () => {
  await dirtyJournaled("see [[a]] draft");
  const rewrite = request();
  daemon.failing.set("documents.save", "documents.conflict");
  const closing = docs().prepareWindowClose();
  daemon.emit("notes.rewrite_request", rewrite);
  expect(doc()?.text).toBe("see [[a]] draft");
  expect(await closing).toBe(false);
  expect(replies()).toEqual([{ opId: "op1", key, applied: false, declinedLeaseId: rewrite.leaseId }]);
  for (const stop of stops) stop();
  stops = [];
  expect(daemon.journals.get(keyId(key))?.text).toBe("see [[a]] draft");
  expect(disk()).toBe("see [[a]]");
});
