/** Runs a command on the block that is selected, or on the one a handle or a menu was opened for. */
import type { EditorState, Line } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { MenuItem } from "../../../ui";
import { composing, heldSinceComposing } from "../../documents/composition";
import { noteHost } from "../editor/guard";
import type { SyntaxNode } from "../markdown/language";
import { toggleTask } from "../taskBox";
import { type BlockKind, convert, kindsFor } from "./convert";
import { level } from "./level";
import { duplicate, move, remove } from "./move";
import { held, type Planned, type Refusal, refusalText } from "./plan";
import { type Unit, unitAt } from "./unit";

/** A block as it was when its handle was drawn or its menu opened. */
export interface SeenBlock {
  docId: string;
  from: number;
  text: string;
}
export const seenNow = (state: EditorState, { from, to }: Unit): SeenBlock => ({
  docId: state.facet(noteHost)?.docId() ?? "",
  from,
  text: state.sliceDoc(from, to),
});

/** What the user can do about it in the source view. */
const TO_SOURCE: ReadonlySet<Refusal> = new Set(["openFence", "sameLine", "many", "differs"]);

/** The first and the last line that are selected. Blank lines around, and the line after three clicks, do not count. */
export function ends({ doc, selection }: EditorState): { first: Line; last: Line } {
  const from = Math.min(...selection.ranges.map((range) => range.from));
  const to = Math.max(...selection.ranges.map((range) => range.to));
  let first = doc.lineAt(from);
  let last = doc.lineAt(to);
  if (to > from && to === last.from) last = doc.line(last.number - 1);
  while (first.number < last.number && !first.text.trim()) first = doc.line(first.number + 1);
  while (first.number < last.number && !last.text.trim()) last = doc.line(last.number - 1);
  return { first, last };
}

/** The one block with all that is selected. */
export function selected(state: EditorState): Unit | null | "unread" | "many" {
  const { first, last } = ends(state);
  const unit = unitAt(state, first.from);
  return unit && unit !== "unread" && last.from > unit.to ? "many" : unit;
}

/** Says why nothing is done. True, like a key that has been handled. */
export function refused(view: EditorView, why: Refusal): true {
  if (why !== "still") view.state.facet(noteHost)?.say(refusalText[why], TO_SOURCE.has(why));
  return true;
}

/**
 * Makes the one change that `command` plans, or says why it is not made. Always true: the key is never left to
 * another command. `seen`: the command was not called from the text, so the cursor stays where it is.
 */
export function runBlock(
  view: EditorView,
  command: (state: EditorState, unit: Unit) => Planned,
  seen?: SeenBlock,
): boolean {
  const { state } = view;
  const open = composing(view);
  // The key that closes a syllable does nothing else. A menu and a handle are not called by it, and say why.
  if (state.readOnly || (!seen && (open || heldSinceComposing(view)))) return true;
  if (open) return refused(view, "composing");
  if (seen && state.facet(noteHost)?.docId() !== seen.docId) return refused(view, "changed");
  const unit = seen ? (seen.from > state.doc.length ? null : unitAt(state, seen.from)) : selected(state);
  if (unit === "unread" || unit === "many") return refused(view, unit);
  if (seen && (!unit || state.sliceDoc(unit.from, unit.to) !== seen.text)) return refused(view, "changed");
  if (!unit) return true;
  const planned = command(state, unit);
  if ("refused" in planned) return refused(view, planned.refused);
  const { spec, at } = planned;
  if (!seen) {
    view.dispatch(spec);
    return true;
  }
  const set = state.changes(spec.changes);
  view.dispatch({
    ...spec,
    selection: spec.userEvent?.startsWith("move") ? spec.selection : held(state, set),
    scrollIntoView: false,
    effects: EditorView.scrollIntoView(at ?? set.mapPos(unit.from, 1)),
  });
  return true;
}

/** The box of a task. */
export const boxOf = (item: SyntaxNode | null) => item?.getChild("Task")?.getChild("TaskMarker");

const KINDS: Record<BlockKind, string> = {
  text: "본문",
  h1: "제목 1단계",
  h2: "제목 2단계",
  h3: "제목 3단계",
  h4: "제목 4단계",
  h5: "제목 5단계",
  h6: "제목 6단계",
  bullet: "글머리표",
  number: "순서 있는 목록",
  task: "할 일",
  quote: "인용",
  callout: "안내",
  code: "코드",
};

/** The menu of a block. What has nowhere to go is left out; what is refused for another reason says it. */
export function blockItems(view: EditorView, unit: Unit): MenuItem[] {
  const { state } = view;
  const seen = seenNow(state, unit);
  type Run = (state: EditorState, unit: Unit) => Planned;
  const item = (label: string, run: Run, shortcut?: string[]): MenuItem => ({
    label,
    shortcut,
    onSelect: () => void runBlock(view, run, seen),
  });
  const going = (label: string, run: Run, shortcut: string[]): MenuItem[] => {
    const planned = run(state, unit);
    return "refused" in planned && planned.refused === "still" ? [] : [item(label, run, shortcut)];
  };
  const tick: Run = (state, { node }) => {
    const box = boxOf(node);
    const spec = box && toggleTask(state, box.from);
    return spec ? { spec } : { refused: "still" };
  };
  const kinds = kindsFor(state, unit).map((kind) => item(KINDS[kind], (state, unit) => convert(state, unit, kind)));
  return [
    ...(kinds.length ? [{ label: "유형 바꾸기", items: kinds, onSelect() {} }] : []),
    ...going("위로 옮기기", (state, unit) => move(state, unit, -1), ["Alt", "↑"]),
    ...going("아래로 옮기기", (state, unit) => move(state, unit, 1), ["Alt", "↓"]),
    ...(unit.item ? going("들여쓰기", (state, unit) => level(state, unit, 1), ["Tab"]) : []),
    ...(unit.item ? going("내어쓰기", (state, unit) => level(state, unit, -1), ["Shift", "Tab"]) : []),
    ...(boxOf(unit.node) ? [item("체크 전환", tick, ["Ctrl", "Enter"])] : []),
    item("복제", duplicate, ["Shift", "Alt", "↓"]),
    { ...item("삭제", remove, ["Ctrl", "Shift", "K"]), danger: true },
  ];
}
