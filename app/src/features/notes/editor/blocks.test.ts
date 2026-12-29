/** What the field has after any change is what it would have made of the note as it is then. */
import { history, redo, undo } from "@codemirror/commands";
import { ensureSyntaxTree, syntaxTree } from "@codemirror/language";
import { Compartment, EditorState, type TransactionSpec } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import { afterEach, expect, test, vi } from "vitest";
import { documentId } from "../../documents/editorLayer";
import { siblings, unitAt } from "../blocks/unit";
import { noteLanguage, noteParser } from "../markdown/language";
import { blocks, type Drawer, drawers, drawnAt, hiddenFolds, type Seen } from "./blocks";
import { code } from "./drawn/code";
import { foldAt, folds, setFold } from "./folds";
import { front } from "./front";
import { SafeWidget } from "./guard";
import { seams } from "./handles";
import { entered, placed } from "./touch";

const language = await noteLanguage();

/** Always the same numbers for a seed (mulberry32). */
function dice(seed: number) {
  let state = seed;
  const below = (count: number) => {
    state = (state + 0x6d2b79f5) | 0;
    let mixed = Math.imul(state ^ (state >>> 15), 1 | state);
    mixed = (mixed + Math.imul(mixed ^ (mixed >>> 7), 61 | mixed)) ^ mixed;
    return ((mixed ^ (mixed >>> 14)) >>> 0) % count;
  };
  const pick = <T>(of: readonly T[]): T => of[below(of.length)] as T;
  return { below, pick };
}

class Table extends SafeWidget {
  override readonly block = true;
  constructor(readonly text: string) {
    super();
  }
  draw() {
    return document.createElement("div");
  }
  same(other: this) {
    return other.text === this.text;
  }
}
let drawnBlocks = 0;
/** Stands for what later tasks draw: tables in place of their text, quotes that are no callouts line by line. */
const others: Drawer = {
  draw(state, seen) {
    drawnBlocks++;
    const { name, from, to, node, shift } = seen;
    if (name === "Table") {
      if (entered(state, from, to)) return null;
      // The place of a child, as a drawer has to find it.
      const child = node.firstChild!;
      const text = `${seen.text}|${state.sliceDoc(from + child.from - shift, from + child.to - shift)}`;
      return [Decoration.replace({ widget: new Table(text), block: true }).range(from, to)];
    }
    if (name !== "Blockquote") return null;
    const { doc } = state;
    const found = [];
    for (let at = from; at <= to; at = doc.lineAt(at).to + 1)
      found.push(Decoration.line({ class: `quote ${seen.text.length}` }).range(at));
    return found;
  },
};
(drawers as Drawer[]).push(others);

const slot = new Compartment();
const lock = new Compartment();
const make = (doc: string, id?: string) =>
  EditorState.create({
    doc,
    extensions: [
      id ? documentId.of(id) : [],
      language,
      history({ newGroupDelay: 0 }),
      EditorState.allowMultipleSelections.of(true),
      [placed, front, folds],
      lock.of([]),
      slot.of(blocks),
    ],
  });
/** The same note, tree, folds and cursor with a field that has just been made. */
const afresh = (state: EditorState) => {
  const bare = state.update({ effects: slot.reconfigure([]) }).state;
  const next = bare.update({ effects: slot.reconfigure(blocks) }).state;
  expect(syntaxTree(next)).toBe(syntaxTree(state));
  return next;
};
/** All of the note is parsed, and the field knows it. */
const read = (state: EditorState) => {
  ensureSyntaxTree(state, state.doc.length, 100_000);
  return state.update({}).state;
};

/** Where the last block begins that the parser has come to: it may be cut. */
function known(state: EditorState): number {
  const tree = syntaxTree(state);
  if (tree.length >= state.doc.length) return Number.POSITIVE_INFINITY;
  const last = tree.topNode.lastChild;
  return last ? state.doc.lineAt(last.from).from : 0;
}

/** Up to where it is told what is hidden: a heading may hide more than the parser has seen. */
function certain(state: EditorState, until: number): number {
  for (const at of [...state.field(folds)].sort((a, b) => a - b))
    if (at < until && (foldAt(state, at)?.to ?? 0) >= until) return at;
  return until;
}

/** All that the field gives, as text, for what begins in front of `until`. */
function given(state: EditorState, until = Number.POSITIVE_INFINITY) {
  const sure = certain(state, until);
  const list = (set: DecorationSet) => {
    const found: string[] = [];
    for (const at = set.iter(); at.value; at.next())
      if (at.from < (at.value.spec.widget || at.value.spec.class ? until : sure))
        found.push(`${at.from}-${at.to} ${JSON.stringify(at.value.spec)}`);
    return found;
  };
  const view = { state } as EditorView;
  return {
    drawn: state
      .facet(EditorView.decorations)
      .map((set) => list(typeof set === "function" ? set(view) : set))
      .filter((found) => found.length),
    atoms: state
      .facet(EditorView.atomicRanges)
      .map((of) => list(of(view) as DecorationSet))
      .filter((found) => found.length),
    hidden: hiddenFolds(state).filter(({ at }) => at < sure),
  };
}

/** True everywhere, also where the parser has not come to. */
function sound(state: EditorState, where: string) {
  const { doc } = state;
  for (const of of state.facet(EditorView.atomicRanges))
    for (const at = of({ state } as EditorView).iter(); at.value; at.next()) {
      const { from, to } = at;
      expect(to, where).toBeLessThanOrEqual(doc.length);
      expect(doc.lineAt(to).to, where).toBe(to);
      if (!(at.value as Decoration).spec.block) continue;
      expect(doc.lineAt(from).from, where).toBe(from);
      expect(entered(state, from, to), `${where}: open ${from}-${to}`).toBe(false);
    }
  for (const fold of hiddenFolds(state)) {
    expect(doc.lineAt(fold.at), where).toMatchObject({ from: fold.at, to: fold.from });
    for (const { empty, head } of state.selection.ranges)
      if (empty) expect(fold.from < head && head <= fold.to, `${where}: folded over the cursor`).toBe(false);
  }
}

const PIECES = [
  "# 하나",
  "## 둘",
  "### 셋",
  "# ",
  "문단 글",
  "두 줄\n문단",
  "```js\nconst a = 1;\n\n# 아님\n```",
  "```\n끝이 없는 코드",
  "| a | b |\n|---|---|\n| 1 | 2 |",
  "> 인용\n> 둘째",
  "> [!NOTE]- 안내\n> 글",
  "> [!TIP]+\n> - 하나\n>\n> > [!BUG]- 안쪽\n이어진",
  "> [!모름] 접지 않는\n> 글",
  "- 하나\n- 둘\n  - 셋",
  "  ```\n  안쪽\n  ```",
  "밑줄 제목\n===",
  "---",
  "<div>\n글\n</div>",
  "    코드",
  "글\n![그림](a.png)\n글",
  "~~~mermaid\ngraph TD; A-->B\n~~~",
  '~~~devbox-db\n{"id":"ops"}\n~~~',
  "",
];
const BITS = [
  "가",
  "a",
  "[!NOTE]",
  "- ",
  "+ ",
  "\n",
  "\n\n",
  "#",
  "# ",
  "`",
  "```",
  "\n```\n",
  "|",
  "> ",
  "---\n",
  " ",
  "=",
  ...PIECES,
];

function randomNote({ below, pick }: ReturnType<typeof dice>): string {
  const head = below(3) ? "" : `---\ntitle: 가\ntags:\n  - 나\n---\n${pick(["", "\n"])}`;
  const body = Array.from({ length: 3 + below(12) }, () => pick(PIECES) + pick(["\n", "\n\n", "\n\n", "\n\n\n"]));
  return head + body.join("") + pick(["", "끝"]);
}

/** One thing that a user or the parser does. */
function step(state: EditorState, { below, pick }: ReturnType<typeof dice>): EditorState {
  const { length } = state.doc;
  const at = () => below(length + 1);
  const now = (...specs: TransactionSpec[]) => state.update(...specs).state;
  const kind = below(20);
  if (kind < 4) return now({ selection: { anchor: at() } });
  if (kind < 6) return now({ selection: { anchor: at(), head: at() } });
  if (kind < 11) {
    const from = below(3) ? state.selection.main.head : at();
    const insert = pick(BITS);
    return now({ changes: { from, insert }, selection: { anchor: from + insert.length }, userEvent: "input.type" });
  }
  if (kind < 14) {
    const from = at();
    return now({ changes: { from, to: Math.min(length, from + 1 + below(pick([2, 12, 60]))) } });
  }
  if (kind < 17) {
    const lines = Array.from({ length: state.doc.lines }, (_, index) => state.doc.line(index + 1).from);
    const found = lines.map((from) => foldAt(state, from)).filter((fold) => fold !== null);
    if (!found.length) return state;
    const { at: line, closed } = pick(found);
    return now({ effects: setFold.of({ at: line, closed: !closed }) });
  }
  if (kind < 19) {
    let next = state;
    (below(3) ? undo : redo)({ state, dispatch: (tr) => (next = tr.state) });
    return next;
  }
  if (!below(4)) return now({ effects: lock.reconfigure(EditorState.readOnly.of(!state.readOnly)) });
  // The parser goes on by itself between two changes.
  ensureSyntaxTree(state, at(), 15);
  return now({});
}

afterEach(() => void vi.restoreAllMocks());

test.each([1, 2, 3, 4, 5, 6, 7, 8])("sixty random notes, sixty steps each: %i", (seed) => {
  const NOTES = Number(process.env.FOLD_NOTES ?? 60);
  let [replaced, folded, cut] = [0, 0, 0];
  for (let index = 0; index < NOTES; index++) {
    const thrown = dice(seed * 1000 + index);
    const note = randomNote(thrown);
    let clock = 0;
    const late = index % 3 === 2;
    const now = late ? vi.spyOn(Date, "now").mockImplementation(() => (clock += thrown.below(12))) : undefined;
    let state = make(note);
    for (let count = 0; count < 60; count++) {
      const before = state;
      state = step(state, thrown);
      const until = known(state);
      const is = given(state, until);
      const want = given(afresh(state), until);
      const text = ({ doc }: EditorState) => JSON.stringify(doc.toString());
      if (JSON.stringify(is) !== JSON.stringify(want))
        expect(is, `${seed}/${index}/${count}: ${text(before)} → ${text(state)}`).toEqual(want);
      sound(state, `${seed}/${index}/${count}`);
      replaced += is.atoms.length;
      folded += is.hidden.length;
      if (until < state.doc.length) cut++;
    }
    now?.mockRestore();
    state = read(state);
    expect(given(state), `${seed}/${index} at the end`).toEqual(given(afresh(state)));
  }
  // The steps have met what they are for.
  expect(Math.min(replaced, folded, cut)).toBeGreaterThan(NOTES);
});

const long = (piece: (index: number) => string) => {
  let note = "";
  for (let index = 0; note.length < 256 * 1024; index++) note += piece(index);
  return note;
};

test("typing between folded callouts reads only nearby lines and shifts later folds", () => {
  const side = "> [!NOTE]- 제목\n> 본문\n\n".repeat(256);
  const state = read(make(side + "문단\n\n" + side));
  const at = side.length + 1;
  const before = hiddenFolds(state);
  expect(before).toHaveLength(512);
  const lines = vi.spyOn(Object.getPrototypeOf(state.doc), "lineAt");
  const next = state.update({ changes: { from: at, insert: "한" }, selection: { anchor: at + 1 } }).state;
  expect(lines.mock.calls.length).toBeLessThan(50);
  lines.mockRestore();
  expect(hiddenFolds(next)).toEqual(hiddenFolds(afresh(next)));
  expect(hiddenFolds(next)[511]!.to).toBe(before[511]!.to + 1);
});

test("restoring a dense edit layer reuses all callout and copy points outside the height map", () => {
  const section = "> [!NOTE]- 제목\n> 본문\n\n~~~text\n값\n~~~\n\n";
  const body = section.repeat(160);
  const back = afresh(read(make(body + "![그림](a.png)", "many-points")));
  const check = (state: EditorState, start: number, open: boolean) => {
    const view = { state, viewport: { from: 0, to: state.doc.length } } as EditorView;
    const middle = { state, viewport: { from: 1000, to: 1100 } } as EditorView;
    const points: number[] = [];
    const pictures: boolean[] = [];
    let staticPoints = 0;
    for (const source of state.facet(EditorView.decorations)) {
      const set = typeof source === "function" ? source(view) : source;
      // CodeMirror draws the offscreen selection lines too. Leave clipping and folds to its own drawing pass.
      if (typeof source === "function") expect(source(middle)).toBe(set);
      for (const at = set.iter(); at.value; at.next()) {
        if (at.value.spec.block) {
          expect(typeof source).not.toBe("function");
          pictures.push(at.from === at.to);
        } else if (at.from === at.to) {
          if (typeof source !== "function") staticPoints++;
          points.push(at.from);
        }
      }
    }
    expect(staticPoints).toBe(0);
    expect(pictures).toEqual([open]);
    expect(hiddenFolds(state)).toHaveLength(160);
    expect(points).toHaveLength(480);
    const positions = (n: number) => [n, n + section.indexOf("> 본문"), n + section.indexOf("~~~text") + 7];
    expect(points.slice(0, 3)).toEqual(positions(start));
    expect(points.slice(-3)).toEqual(positions(start + body.length - section.length));
  };
  check(back, 0, false);
  check(back.update({ selection: { anchor: body.length - 5, head: 1 } }).state, 0, false);
  const changed = back.update({ changes: { from: 0, insert: "앞\n\n" }, selection: { anchor: body.length + 5 } }).state;
  check(read(changed), 3, true);
});

test("restoring a dense edit layer keeps height and line break hints from inline widgets", () => {
  class Hint extends SafeWidget {
    constructor(private readonly tall: boolean) {
      super();
    }
    override get estimatedHeight() {
      return this.tall ? 10 : -1;
    }
    override get lineBreaks() {
      return this.tall ? 0 : 1;
    }
    draw() {
      return document.createElement("span");
    }
    same(other: this) {
      return this === other;
    }
  }
  const hints = [new Hint(true), new Hint(false)];
  vi.spyOn(code, "draw").mockImplementation((_, seen) =>
    seen.name === "FencedCode" ? hints.map((widget, i) => Decoration.widget({ widget }).range(seen.from + i)) : null,
  );
  const state = read(make("> [!NOTE]+ 제목\n> 본문\n\n".repeat(160) + "~~~text\n값\n~~~"));
  const fixed = [];
  for (const set of state.facet(EditorView.decorations)) {
    if (typeof set === "function") continue;
    for (const at = set.iter(); at.value; at.next()) if (at.value.spec.widget) fixed.push(at.value.spec.widget);
  }
  expect(fixed).toEqual(hints);
});

test("dense folded callouts take one pass for drag boundaries and a binary search for a cursor", () => {
  const count = 1024;
  const state = read(make("> [!NOTE]- 제목\n> 본문\n\n".repeat(count)));
  const hidden = hiddenFolds(state);
  expect(hidden).toHaveLength(count);
  const unit = unitAt(state, 0, 0);
  const among = unit && unit !== "unread" ? siblings(state, unit) : [];
  expect(among).toHaveLength(count);
  let visits = 0;
  for (const fold of hidden) {
    const { to } = fold;
    Object.defineProperty(fold, "to", {
      get() {
        visits++;
        return to;
      },
    });
  }
  expect(seams(state, among)).toHaveLength(count + 1);
  expect.soft(visits).toBeLessThanOrEqual(3 * count);
  visits = 0;
  const anchor = hidden[count - 1]!.from;
  const moved = state.update({ selection: { anchor } }).state;
  expect(visits).toBeLessThan(50);
  expect(hiddenFolds(moved)).toBe(hidden);
  const atoms = (state: EditorState) => state.facet(EditorView.atomicRanges).at(-1)!({ state } as EditorView);
  expect(atoms(moved)).toBe(atoms(state));
  const inside = moved.update({ selection: { anchor: anchor + 1 } }).state;
  expect(hiddenFolds(inside)).toHaveLength(count - 1);
  expect(hiddenFolds(inside.update({ selection: { anchor } }).state)).toEqual(hidden);
});

test.each(["", "일반 문단 $& $1 [태그] (괄호)"])("restoring both decorated notes after %j", (plain) => {
  const text = "> [!NOTE]- 제목\n> 본문\n\n".repeat(64);
  const data = '~~~devbox-db\n{"id":"ops","name":"$& $1 [열]"}\n~~~';
  const note = afresh(read(make(text, "blocks")));
  const db = afresh(read(make(data, "database")));
  const other = afresh(read(make(plain, "plain")));
  expect(other.sliceDoc()).toBe(plain);
  expect(given(other)).toEqual({ drawn: [], atoms: [], hidden: [] });
  const draw = vi.spyOn(drawers[0]!, "draw");
  const restore = (state: EditorState, source: string) => {
    const back = afresh(state);
    expect(back.sliceDoc()).toBe(source);
    expect(given(back)).toEqual(given(state));
  };
  restore(note, text);
  restore(db, data);
  restore(other, plain);
  expect(draw).not.toHaveBeenCalled();
});

test("restoring a long plain note skips the full block walk until a third plain note evicts it", () => {
  const a = afresh(read(make("문단\n\n".repeat(300), "plain-large")));
  const draw = vi.spyOn(drawers[0]!, "draw");
  expect(given(afresh(a))).toEqual(given(a));
  expect(draw).not.toHaveBeenCalled();
  const b = afresh(read(make("다른 문단", "plain-next")));
  draw.mockClear();
  expect(given(afresh(a))).toEqual(given(a));
  expect(draw).not.toHaveBeenCalled();
  expect(given(afresh(b))).toEqual(given(b));
  expect(draw).not.toHaveBeenCalled();
  afresh(read(make("셋째 문단", "plain-third")));
  draw.mockClear();
  expect(given(afresh(a))).toEqual(given(a));
  expect(draw).toHaveBeenCalledTimes(300);
});

test("restoring a note with only a closed heading keeps the plain note too", () => {
  const note = read(make("# 제목\n\n본문", "heading"));
  const closed = afresh(note.update({ effects: setFold.of({ at: 0, closed: true }) }).state);
  expect(hiddenFolds(closed)).toHaveLength(1);
  const plain = afresh(read(make("일반 문단", "paragraph")));
  afresh(read(make("다른 문단", "paragraph-next")));
  const draw = vi.spyOn(drawers[0]!, "draw");
  expect(given(afresh(closed))).toEqual(given(closed));
  expect(given(afresh(plain))).toEqual(given(plain));
  expect(draw).not.toHaveBeenCalled();
});

test("restoring the same note skips the full block walk, but a third decorated note evicts the oldest", () => {
  const a = afresh(read(make("문단\n\n".repeat(300) + '~~~devbox-db\n{"id":"ops"}\n~~~', "a")));
  const b = afresh(read(make("> [!NOTE] 둘째 문서", "b")));
  const draw = vi.spyOn(drawers[0]!, "draw");
  const back = afresh(a);
  expect(given(back)).toEqual(given(a));
  expect(draw.mock.calls.length).toBe(0);
  afresh(b);
  afresh(read(make("> [!NOTE] 셋째 문서", "c")));
  draw.mockClear();
  expect(given(afresh(a))).toEqual(given(a));
  expect(draw).toHaveBeenCalledTimes(301);
});

test("restoring a plain revision drops the previous decorations for that document", () => {
  const note = afresh(read(make('~~~devbox-db\n{"id":"old"}\n~~~', "revision")));
  const bare = note.update({ effects: slot.reconfigure([]) }).state;
  const changed = bare.update({ changes: { from: 0, to: bare.doc.length, insert: "일반 문단" } }).state;
  const plain = changed.update({ effects: slot.reconfigure(blocks) }).state;
  expect(given(plain)).toEqual({ drawn: [], atoms: [], hidden: [] });
  const draw = vi.spyOn(drawers[0]!, "draw");
  expect(given(afresh(note))).toEqual(given(note));
  expect(draw).toHaveBeenCalledTimes(1);
});

test("restoring a note after a change while hidden draws the new text and fold state", () => {
  const note = afresh(read(make("# 제목\n\n글\n\n~~~devbox-db\n하나\n~~~", "folded")));
  const bare = note.update({ effects: slot.reconfigure([]) }).state;
  const folded = bare.update({ effects: setFold.of({ at: 0, closed: true }) }).state;
  expect(hiddenFolds(folded.update({ effects: slot.reconfigure(blocks) }).state)).toHaveLength(1);
  const changed = bare.update({ changes: { from: 0, to: bare.doc.length, insert: "새 문단" } }).state;
  expect(given(changed.update({ effects: slot.reconfigure(blocks) }).state)).toEqual(given(make("새 문단")));
});

test("a letter in a long note has a few blocks drawn again", () => {
  let state = read(make(long((index) => `${PIECES[index % 7]} ${index}\n\n${PIECES[8 + (index % 6)]}\n\n`)));
  const type = (at: number) => {
    drawnBlocks = 0;
    state = state.update({ changes: { from: at, insert: "가" }, selection: { anchor: at + 1 } }).state;
    expect(syntaxTree(state).length).toBe(state.doc.length);
    return drawnBlocks;
  };
  const middle = state.doc.lineAt(128 * 1024).to;
  // The cursor comes from far away.
  type(middle);
  for (const at of [middle + 1, middle + 2, middle + 3]) expect(type(at)).toBeLessThanOrEqual(6);
  drawnBlocks = 0;
  state.update({ selection: { anchor: middle + 1 } });
  expect(drawnBlocks).toBeLessThanOrEqual(6);
});

test.each([
  // The parser reads a block without a pause, so that only the second note is cut.
  ["one text", false, (index: number) => `줄 ${index} 글이 이어진다\n`],
  ["code, tables and text", true, (index: number) => `# 제목 ${index}\n\`\`\`\n코드\n\`\`\`\n> 인용\n글 ${index}\n`],
  ["one long code", false, (index: number) => (index ? `코드 ${index}\n` : "```\n")],
])("of a long note without a blank line no long piece is read apart: %s", (_, late, piece) => {
  let state = read(make(long(piece)));
  const parse = vi.spyOn(noteParser, "parse");
  let clock = 0;
  vi.spyOn(Date, "now").mockImplementation(() => (clock += 30));
  let [longest, cut] = [0, 0];
  for (const at of [10, 100_000, 200_000, 200_001, state.doc.length]) {
    state = state.update({ changes: { from: at, insert: "가" }, selection: { anchor: at + 1 } }).state;
    sound(state, String(at));
    if (syntaxTree(state).length < state.doc.length) cut++;
    for (const [text] of parse.mock.calls) longest = Math.max(longest, (text as string).length);
  }
  expect(longest).toBeLessThanOrEqual(32 * 1024);
  expect(cut > 0).toBe(late);
});

test("a block behind what is parsed is drawn from its own text, and keeps a database closed at the cursor", () => {
  const note = `${"글\n\n".repeat(400)}\`\`\`devbox-db\n하나\n\`\`\`\n\n끝`;
  let state = read(make(note));
  const from = note.indexOf("```");
  const texts = () => {
    const found: string[] = [];
    for (const set of state.facet(EditorView.decorations))
      if (typeof set !== "function")
        for (const at = set.iter(); at.value; at.next()) found.push(at.value.spec.widget.source);
    return found;
  };
  expect(texts()).toEqual(["하나"]);
  let clock = 0;
  vi.spyOn(Date, "now").mockImplementation(() => (clock += 30));
  state = state.update({ changes: { from: 0, insert: "가" }, selection: { anchor: 1 } }).state;
  expect(syntaxTree(state).length).toBeLessThan(from);
  expect(texts()).toEqual(["하나"]);
  // Another program changes the text of it.
  state = state.update({ changes: { from: from + 14, insert: "둘 " } }).state;
  expect(texts()).toEqual(["둘 하나"]);
  expect(drawnAt(state, from + 6)).toEqual({ from: from + 1, to: from + 22 });
  state = state.update({ selection: { anchor: from + 6 } }).state;
  expect([texts(), drawnAt(state, from + 6)]).toEqual([["둘 하나"], { from: from + 1, to: from + 22 }]);
  for (const set of state.facet(EditorView.decorations))
    if (typeof set !== "function")
      set.between(from + 6, from + 6, (_a, _b, decoration) => {
        if (decoration.spec.widget) expect(decoration.spec.widget.found).toBe(5);
      });
});

test("a retained definition over 32 KiB updates its match outside the parsed prefix", () => {
  const note = "글\n\n".repeat(400) + "~~~devbox-db\n" + "x".repeat(33000) + "\n~~~\n끝";
  let state = read(make(note));
  const from = note.indexOf("~~~");
  let clock = 0;
  vi.spyOn(Date, "now").mockImplementation(() => (clock += 30));
  state = state.update({ changes: { from: 0, insert: "가" }, selection: { anchor: 1 } }).state;
  expect(syntaxTree(state).length).toBeLessThan(from);
  const found = () => {
    const offsets: number[] = [];
    for (const set of state.facet(EditorView.decorations))
      if (typeof set !== "function")
        set.between(from + 2, from + 2, (_a, _b, d) => {
          if (d.spec.widget) offsets.push(d.spec.widget.found);
        });
    return offsets;
  };
  state = state.update({ selection: { anchor: from + 18 } }).state;
  expect(found()).toEqual([17]);
  state = state.update({ selection: { anchor: 1 } }).state;
  expect(found()).toEqual([undefined]);
});

test("nothing that is drawn asks for the text of a paragraph of several lines", () => {
  const state = make("하나\n둘");
  const seen = {
    name: "Paragraph",
    from: 0,
    to: 4,
    get text(): string {
      throw new Error("read");
    },
    node: syntaxTree(state).topNode.firstChild!,
    shift: 0,
  } satisfies Seen;
  for (const drawer of drawers) if (drawer !== others) expect(drawer.draw(state, seen)).toBeNull();
});
