/** Taking a list item one level deeper or back, with all that is under it. */
import type { EditorState, Text } from "@codemirror/state";
import { counts, type Edit, hung, markBehind, markOf, numbered, numberedFrom, textColumn, width } from "./items";
import { fixed } from "./move";
import { checked, held, type Planned } from "./plan";
import { entriesWith, reads } from "./shape";
import { inside, siblings, span, type Unit } from "./unit";

/** The blanks in front of an item; of one that begins on the line of another item as many as there are columns. */
export function leadOf(doc: Text, unit: Unit): string {
  const lead = markOf(doc, unit)?.lead ?? "";
  return lead.trim() ? " ".repeat(width(lead)) : lead;
}

/** The items of the last list in an item, and whether nothing comes behind it. */
function children(doc: Text, { node }: Unit): { items: Unit[]; last: boolean } {
  const blocks = node ? inside(node) : [];
  const at = blocks.findLastIndex(({ name }) => name.endsWith("List"));
  const items = blocks[at] ? inside(blocks[at]).map((item) => span(doc, item, true)) : [];
  return { items, last: at === blocks.length - 1 };
}

/** The items that stood behind one that has gone back come under it: at least as deep as its text is then. */
function under(doc: Text, unit: Unit, lead: string, mark: string, behind: Unit[], counted: boolean): Edit[] {
  const was = markOf(doc, unit);
  const rest = doc.lineAt(unit.from).text.slice((was?.lead.length ?? 0) + (was?.text.length ?? 0));
  const text = textColumn(lead + mark + rest, lead.length + mark.length);
  const { items, last } = children(doc, unit);
  // They go on with the numbers of the items that are there already.
  const above = last && counts(doc, items) ? Number(markOf(doc, items.at(-1) as Unit)?.number) : 0;
  return behind.flatMap((item, index) => {
    const its = markOf(doc, item);
    if (!its) return [];
    const deep = width(its.lead) < text ? " ".repeat(text) : its.lead;
    return hung(doc, item, deep, counted ? numbered(its, above + index + 1) : its.text);
  });
}

/** One level deeper (1) or back (-1). Only the item and what is under it may be at another level then. */
export function level(state: EditorState, unit: Unit, dir: 1 | -1): Planned {
  const { doc } = state;
  const why = fixed(unit);
  if (why) return { refused: why };
  const own = markOf(doc, unit);
  const list = unit.item ? unit.node?.parent : null;
  if (!own || !list) return { refused: "still" };
  const all = siblings(state, unit);
  const at = all.findIndex(({ from }) => from === unit.from);
  const [above, behind] = [all[at - 1], all.slice(at + 1)];
  const counted = counts(doc, all);
  let edits: Edit[];
  let mark: string;
  if (dir > 0) {
    const over = above && markOf(doc, above);
    if (!over) return { refused: "still" };
    const { items, last } = children(doc, above);
    const child = items.at(-1);
    const column = textColumn(doc.lineAt(above.from).text, over.lead.length + over.text.length);
    mark = own.number === undefined ? own.text : numbered(own, 1);
    if (child && last) mark = markBehind(state, child);
    edits = hung(doc, unit, child ? leadOf(doc, child) : " ".repeat(column), mark);
    if (counted) edits.push(...numberedFrom(doc, behind, Number(own.number)));
  } else {
    if (list.parent?.name !== "ListItem") return { refused: "still" };
    const parent = span(doc, list.parent, true);
    const lead = leadOf(doc, parent);
    mark = markBehind(state, parent);
    edits = [...hung(doc, unit, lead, mark), ...under(doc, unit, lead, mark, behind, counted)];
    const outer = siblings(state, parent);
    const next = outer.slice(outer.findIndex(({ from }) => from === parent.from) + 1);
    if (counts(doc, outer)) edits.push(...numberedFrom(doc, next, Number(markOf(doc, parent)?.number) + 2));
  }
  const set = state.changes(edits);
  const right = (before: string, after: string, from: number) =>
    reads(
      after,
      entriesWith(before, unit.from - from, true, (own) =>
        own.map(([depth, list, text], index) => [depth + dir, index ? list : /^\d/.test(mark) ? "1" : "-", text]),
      ),
    );
  return checked(state, set, "move.block.level", right, held(state, set), unit.from);
}
