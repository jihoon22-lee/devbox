import { Compartment, EditorState, Text } from "@codemirror/state";
import { afterEach, expect, test, vi } from "vitest";
import { inSummary, summaryMarks } from "./summary";

afterEach(() => vi.restoreAllMocks());

const start = "<!-- devbox:summary:pc -->";
const end = "<!-- /devbox:summary -->";
const marked = [start, "오늘", end, "메모"];
const inside = start.length + 1;

test.each([true, false])("a note without markers is scanned once across view changes (field first %s)", (first) => {
  const doc = Text.of(Array.from({ length: 4096 }, () => "일반 문단"));
  const lines = vi.spyOn(doc, "iterLines");
  const slot = new Compartment();
  let state = EditorState.create({ doc, extensions: slot.of(first ? summaryMarks : []) });
  expect(inSummary(state, inside)).toBe(false);
  expect(lines).toHaveBeenCalledOnce();
  lines.mockClear();
  for (const enabled of [!first, first]) {
    state = state.update({ effects: slot.reconfigure(enabled ? summaryMarks : []) }).state;
    expect(state.doc).toBe(doc);
    expect(inSummary(state, inside)).toBe(false);
  }
  expect(lines).not.toHaveBeenCalled();
});

test("a different note or an equal-length edit can introduce a protected summary", () => {
  const note = marked.join("\n");
  const plain = EditorState.create({ doc: "가".repeat(note.length), extensions: summaryMarks });
  expect(inSummary(plain, inside)).toBe(false);
  expect(inSummary(EditorState.create({ doc: note }), inside)).toBe(true);
  const edited = plain.update({ changes: { from: 0, to: note.length, insert: note } }).state;
  expect(inSummary(edited, inside)).toBe(true);
  expect(inSummary(edited, edited.doc.line(4).from)).toBe(false);

  // An ordinary edit below the summary only scans the changed line.
  const tail = edited.update({ changes: { from: edited.doc.length, insert: "!" } }).state;
  expect(inSummary(tail, inside)).toBe(true);
  expect(inSummary(EditorState.create({ doc: tail.doc }), inside)).toBe(true);
});

test.each([start, end])("a lone boundary survives a new field even without a matching pair (%s)", (line) => {
  const doc = Text.of([line, "본문"]);
  const bare = EditorState.create({ doc });
  expect(inSummary(bare, inside)).toBe(false);
  expect(EditorState.create({ doc, extensions: summaryMarks }).field(summaryMarks).size).toBe(1);
});

test("a failed field scan cannot mark a protected document as empty", () => {
  vi.useFakeTimers();
  try {
    const doc = Text.of(marked);
    const failure = new Error("interrupted scan");
    const report = vi.spyOn(console, "error").mockImplementation(() => {});
    vi.spyOn(doc, "iterLines").mockImplementationOnce(() => {
      throw failure;
    });
    const slot = new Compartment();
    const failed = EditorState.create({ doc, extensions: slot.of(summaryMarks) });
    expect(report).toHaveBeenCalledWith("note editor", failure);
    const bare = failed.update({ effects: slot.reconfigure([]) }).state;
    expect(inSummary(bare, inside)).toBe(true);
    const restored = bare.update({ effects: slot.reconfigure(summaryMarks) }).state;
    expect(inSummary(restored, inside)).toBe(true);
  } finally {
    vi.runOnlyPendingTimers();
    vi.useRealTimers();
  }
});
