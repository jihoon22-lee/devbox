import { ChangeSet, EditorState, Text, type Transaction } from "@codemirror/state";
import { afterEach, expect, test, vi } from "vitest";
import { editedText, editorText, initialText } from "./editorText";

afterEach(() => vi.restoreAllMocks());

function open(source: string) {
  const { doc, extension } = initialText(source);
  return EditorState.create({ doc, extensions: extension });
}
function apply(first: Transaction, second?: Transaction) {
  const update = {
    startState: first.startState,
    state: second?.state ?? first.state,
    transactions: second ? [first, second] : [first],
    changes: second ? first.changes.compose(second.changes) : first.changes,
  };
  return editedText(update);
}

test("only the latest version owns the string, even when old states remain reachable", () => {
  let current = open("처음\r\n줄\r끝");
  const states = [current];
  for (let i = 0; i < 200; i++) {
    const next = current.update({ changes: { from: current.doc.length, insert: String(i) } });
    apply(next);
    current = next.state;
    states.push(current);
  }
  const old = vi.spyOn(states[0]!.doc, "toString");
  const latest = vi.spyOn(current.doc, "toString");
  expect(editorText(states[0]!)).toBe("처음\n줄\n끝");
  expect(editorText(current)).toBe("처음\n줄\n끝" + Array.from({ length: 200 }, (_, i) => String(i)).join(""));
  expect(old).toHaveBeenCalledTimes(1);
  expect(latest).not.toHaveBeenCalled();
});

test("a replacement of exactly the same length outside the listener never supplies a stale prefix", () => {
  const original = open("aaaa");
  const replacement = original.update({ changes: { from: 0, to: 4, insert: "bbbb" } }).state;
  const next = replacement.update({ changes: { from: 1, insert: "🧩" } });
  expect(apply(next)).toBe("b🧩bbb");
  expect(editorText(next.state)).toBe("b🧩bbb");
  expect(editorText(original)).toBe("aaaa");
});

test("a mismatched final transaction or change length falls back to the actual editor", () => {
  const startState = open("abcd");
  const correct = startState.update({ changes: { from: 1, to: 2, insert: "한" } });
  const unrelated = startState.update({ changes: { from: 2, to: 3, insert: "문" } });
  const inconsistent = { startState, state: correct.state, transactions: [unrelated], changes: unrelated.changes };
  expect(editedText(inconsistent)).toBe("a한cd");
  const second = correct.state.update({ changes: { from: 4, insert: "!" } });
  const wrong = {
    startState: correct.state,
    state: second.state,
    transactions: [second],
    changes: ChangeSet.empty(4),
  };
  expect(editedText(wrong)).toBe("a한cd!");
  expect(editorText(second.state)).toBe("a한cd!");
});

test("composed changes stay in UTF-16 offsets through adjacent edits and line endings", () => {
  let state = open("한글\r\n\n👩‍💻\r끝");
  const inserts = ["\r", "가", "\n\n", "ㄱ", "🇰🇷", "e\u0301", "A\r\nB", "✍️", "", "👩‍💻"];
  for (let n = 0; n < 200; n++) {
    const point = (n * 19) % (state.doc.length + 1);
    const first = state.update({
      changes: {
        from: point,
        to: Math.min(state.doc.length, point + (n % 5)),
        insert: inserts[n % inserts.length],
      },
    });
    const second = first.state.update({
      changes: [
        { from: 0, insert: "始" },
        { from: first.newDoc.length, insert: Text.of(["", "끝"]) },
      ],
    });
    const actual = apply(first, second);
    state = second.state;
    expect(actual).toBe(state.doc.toString());
    expect(editorText(state)).toBe(actual);
  }
});
