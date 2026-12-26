/** Moving, copying and deleting a block. Each makes one change of whole lines, or says why there is none. */
import type { ChangeSpec, EditorState, Text } from "@codemirror/state";
import { textStart } from "../editor/caret";
import type { SyntaxNode } from "../markdown/language";
import { counts, type Edit, edited, markOf, numbered, numberedFrom, remarked } from "./items";
import { type Carried, checked, firstOf, held, type Planned, type Refusal } from "./plan";
import { alike, replaced, type Shape, shape } from "./shape";
import { keepsSummary } from "./summary";
import { around, inside, siblings, span, type Unit } from "./unit";

const refuse = (refused: Refusal): Planned => ({ refused });
const text = (doc: Text, { from, to }: Unit) => doc.sliceString(from, to);
const between = (doc: Text, upper: Unit, lower: Unit) => doc.sliceString(upper.to, lower.from);
const apart = (gap: string) => /\n[ \t]*\n/.test(gap);

/** Code that begins in a block and has no end. At the top level all the rest of the note is in it. */
function openFence({ node }: Unit): boolean {
  const open = (node: SyntaxNode): boolean =>
    node.name === "FencedCode" ? node.getChildren("CodeMark").length < 2 : inside(node).some(open);
  return !!node && open(node);
}

/** Why none of the commands does anything with a block. */
export function fixed(unit: Unit): Refusal | null {
  if (!unit.node) return "front";
  return openFence(unit) ? "openFence" : null;
}

/** An item that begins on the line of the one it is in. */
const shares = (doc: Text, { from, item, node }: Unit) => item && !!node && !!doc.sliceString(from, node.from).trim();

/** The block with those it stands among: all items of its list, or two blocks on either side. */
function row(state: EditorState, unit: Unit): { all: Unit[]; at: number } | "unread" {
  const all = unit.item ? siblings(state, unit) : around(state, unit.from, unit.to, 2);
  return all === "unread" ? all : { all, at: all.findIndex(({ from }) => from === unit.from) };
}

/** Whether a part of the note reads as `want` makes of what it was. */
const reads =
  (want: (before: Shape, from: number) => Shape | null) => (before: string, after: string, from: number) => {
    const wanted = want(shape(before), from);
    return !!wanted && alike(wanted, shape(after));
  };

/** The change when it is right, and when what Devbox writes into the note itself stays as it is. */
const relaid: typeof checked = (state, ...change) => {
  const planned = checked(state, ...change);
  if ("refused" in planned) return planned;
  const after = state.changes(planned.spec.changes).apply(state.doc);
  return keepsSummary(state.doc, after) ? planned : refuse("summary");
};

/** Changes places with the block above or below. What is between the two stays, and so do the numbers. */
export function move(state: EditorState, unit: Unit, dir: -1 | 1): Planned {
  const { doc } = state;
  const why = fixed(unit);
  if (why) return refuse(why);
  const near = row(state, unit);
  if (near === "unread") return refuse(near);
  const { all, at } = near;
  const other = all[at + dir];
  if (!other) return refuse("still");
  if (openFence(other)) return refuse("openFence");
  const [upper, lower] = dir < 0 ? [other, unit] : [unit, other];
  if (shares(doc, upper)) return refuse("sameLine");

  const [mark, instead] = unit.item ? [markOf(doc, unit), markOf(doc, other)] : [];
  const change = mark?.number !== undefined && instead?.number !== undefined;
  const own = change ? remarked(doc, unit, numbered(mark, instead.number ?? "")) : [];
  const moved = edited(doc, other, change ? remarked(doc, other, numbered(instead, mark.number ?? "")) : []);
  const gap = between(doc, upper, lower);
  const [above, below] = dir < 0 ? [all[at - 2], all[at + 1]] : [all[at - 1], all[at + 2]];
  const lead = above && !apart(between(doc, above, upper)) ? "\n" : "";
  const tail = below && !apart(between(doc, lower, below)) ? "\n" : "";

  // The block itself stays in the text, and with it the cursor: the other one goes to its other side.
  const swap = (gap: string, lead: string, tail: string) => () => {
    const set = state.changes(
      dir > 0
        ? [{ from: unit.from, insert: lead + moved.text + gap }, ...own, { from: unit.to, to: other.to, insert: tail }]
        : [
            { from: other.from, to: unit.from, insert: lead },
            ...own,
            { from: unit.to, insert: gap + moved.text + tail },
          ],
    );
    const start = dir > 0 ? set.mapPos(unit.from, -1) + lead.length : set.mapPos(unit.to, -1) + gap.length;
    const right = reads((before, from) => {
      const own: Shape[] = [];
      const rest = replaced(before, upper.from - from, unit.item, (shape) => {
        own.push(shape);
        return [];
      });
      return rest && replaced(rest, lower.from - from, unit.item, (shape) => [shape, ...own]);
    });
    const carried: Carried = { from: other.from, to: other.to, at: (pos) => start + moved.at(pos) };
    return relaid(state, set, "move.block", right, held(state, set, carried));
  };
  const tries = [swap(gap, "", "")];
  if (!unit.item) {
    const wide = apart(gap) ? gap : "\n\n";
    if (wide !== gap) tries.push(swap(wide, "", ""));
    if (lead || tail) tries.push(swap(wide, lead, tail));
  }
  return firstOf(tries);
}

/** Moves a block in front of `before`, which is one of its siblings, or behind the last one of them. */
export function moveTo(state: EditorState, unit: Unit, before: Unit | null): Planned {
  const { doc } = state;
  const why = fixed(unit);
  if (why) return refuse(why);
  const near = row(state, unit);
  if (near === "unread") return refuse(near);
  const { all, at } = near;
  const is = (other: Unit | undefined) => other?.from === before?.from;
  if (before && before.item !== unit.item) return refuse("still");
  if (is(all[at + 1]) || (before && is(unit))) return refuse("still");
  if (is(all[at + 2])) return move(state, unit, 1);
  if (before && is(all[at - 1])) return move(state, unit, -1);

  // The two that it comes between.
  const there = unit.item ? all : around(state, before?.from ?? doc.length, before?.from ?? doc.length, 1);
  if (there === "unread") return refuse(there);
  const to = before ? there.findIndex(is) : there.length;
  if (to < 0) return refuse("still");
  const [upper, lower] = [there[to - 1], there[to]];
  if ((upper && openFence(upper)) || (lower && openFence(lower))) return refuse("openFence");
  if (lower && shares(doc, lower)) return refuse("sameLine");

  // Each place in a list keeps its number.
  const order = all.filter((one) => one !== all[at]);
  order.splice(to > at ? to - 1 : to, 0, all[at] as Unit);
  const marks = unit.item ? all.map((one) => markOf(doc, one)) : [];
  const edits = (one: Unit): Edit[] => {
    const [mark, place] = [marks[all.indexOf(one)], marks[order.indexOf(one)]];
    return mark?.number === undefined || place?.number === undefined
      ? []
      : remarked(doc, one, numbered(mark, place.number));
  };
  const [first, second] = lower ? [lower, there[to + 1]] : [there[to - 2], upper];
  let gap = "\n\n";
  if (upper && lower) gap = between(doc, upper, lower);
  else if (unit.item && first && second) gap = between(doc, first, second);

  const [prev, next] = [all[at - 1], all[at + 1]];
  const moved = edited(doc, unit, unit.item ? edits(all[at] as Unit) : []);
  const numbers = unit.item ? all.flatMap((one, index) => (index === at ? [] : edits(one))) : [];
  let own: Shape | undefined;
  const put = (cut: ChangeSpec, wide: boolean) => () => {
    const insert = wide ? `\n\n${moved.text}\n\n` : lower ? moved.text + gap : gap + moved.text;
    const place = lower && !wide ? lower.from : (upper?.to ?? 0);
    const set = state.changes([cut, { from: place, to: wide ? lower?.from : place, insert }, ...numbers]);
    const start = set.mapPos(place, -1) + insert.indexOf(moved.text);
    const right = reads((before, from) => {
      let want: Shape | null = before;
      want = replaced(before, unit.from - from, unit.item, (shape) => {
        own = shape;
        return [];
      });
      own ??= shape(text(doc, unit))[1] as Shape;
      const mine = own;
      const beside = lower ?? upper;
      const rest = want ?? before;
      const here =
        beside && replaced(rest, beside.from - from, unit.item, (shape) => (lower ? [mine, shape] : [shape, mine]));
      return here ?? want;
    });
    const carried: Carried = { from: unit.from, to: unit.to, at: (pos) => start + moved.at(pos) };
    const planned = relaid(state, set, "move.block", right, held(state, set, carried));
    return "refused" in planned ? planned : { ...planned, at: start };
  };
  const cuts: ChangeSpec[] = [next ? { from: unit.from, to: next.from } : { from: prev?.to ?? unit.from, to: unit.to }];
  if (prev && next && !unit.item) cuts.push({ from: prev.to, to: next.from, insert: "\n\n" });
  const close = !!upper && !!lower && !unit.item && !apart(gap);
  return firstOf(cuts.flatMap((cut) => (close ? [put(cut, false), put(cut, true)] : [put(cut, false)])));
}

/** The definition of a database: a second one would be one of the same rows. */
function database(doc: Text, { item, node }: Unit): boolean {
  const info = !item && node?.name === "FencedCode" ? node.getChild("CodeInfo") : null;
  return !!info && /^devbox-db(?:\s|$)/.test(doc.sliceString(info.from, info.to));
}

/** Puts a copy below. The numbers behind go up by one in a list that counts. */
export function duplicate(state: EditorState, unit: Unit): Planned {
  const { doc } = state;
  const why = fixed(unit) ?? (database(doc, unit) ? "database" : null);
  if (why) return refuse(why);
  const near = row(state, unit);
  if (near === "unread") return refuse(near);
  const { all, at } = near;
  const [prev, next] = [all[at - 1], all[at + 1]];
  let gap = "\n\n";
  if (unit.item) gap = next ? between(doc, unit, next) : prev ? between(doc, prev, unit) : "\n";
  const mark = unit.item && counts(doc, all) ? markOf(doc, unit) : null;
  const number = Number(mark?.number) + 1;
  const copy = edited(doc, unit, mark ? remarked(doc, unit, numbered(mark, number)) : []);
  const start = unit.to + gap.length;
  const planned = relaid(
    state,
    [{ from: unit.to, insert: gap + copy.text }, ...(mark ? numberedFrom(doc, all.slice(at + 1), number + 1) : [])],
    "input.block.duplicate",
    reads((before, from) => replaced(before, unit.from - from, unit.item, (own) => [own, own])),
    { anchor: start + copy.at(textStart(state, unit.from)) },
  );
  return "refused" in planned ? planned : { ...planned, at: start };
}

/** Deletes a block. The numbers behind it close up in a list that counts. */
export function remove(state: EditorState, unit: Unit): Planned {
  const { doc } = state;
  const why = fixed(unit);
  if (why) return refuse(why);
  const right = reads((before, from) => replaced(before, unit.from - from, unit.item, () => []));
  const near = row(state, unit);
  if (near === "unread") return refuse(near);
  const { all, at } = near;
  const list = unit.item && all.length === 1 ? unit.node?.parent : null;
  if (list?.parent?.type.isTop) return remove(state, span(doc, list));
  if (list) {
    // The list in an item goes with its only item, and with the blank lines above it.
    let above = doc.lineAt(unit.from);
    do above = doc.line(above.number - 1);
    while (!above.text.trim());
    return relaid(state, { from: above.to, to: unit.to }, "delete.block", right, { anchor: above.to });
  }

  const [prev, next] = [all[at - 1], all[at + 1]];
  const mark = unit.item && counts(doc, all) ? markOf(doc, unit) : null;
  const closed = mark ? numberedFrom(doc, all.slice(at + 1), Number(mark.number)) : [];
  const cuts: Edit[] = [];
  if (next) cuts.push({ from: unit.from, to: next.from, insert: "" });
  if (prev) cuts.push({ from: prev.to, to: unit.to, insert: "" });
  if (prev && next && !unit.item) cuts.push({ from: prev.to, to: next.from, insert: "\n\n" });
  if (!cuts.length) cuts.push({ from: unit.from, to: unit.to, insert: "" });
  return firstOf(
    cuts.map((cut) => () => {
      const set = state.changes([cut, ...closed]);
      const anchor = next ? set.mapPos(textStart(state, next.from), 1) : set.mapPos(prev?.to ?? unit.from, -1);
      return relaid(state, set, "delete.block", right, { anchor });
    }),
  );
}
