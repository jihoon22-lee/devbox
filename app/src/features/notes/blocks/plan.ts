/** A command as one change of the note that has been read again before it is made. */
import { isolateHistory } from "@codemirror/commands";
import type { ChangeSet, ChangeSpec, EditorState, TransactionSpec } from "@codemirror/state";
import { frontEnd } from "../markdown/front";
import { clashes } from "./shape";
import { around } from "./unit";

export type Refusal =
  | "front"
  | "frontMade"
  | "openFence"
  | "sameLine"
  | "database"
  | "summary"
  | "many"
  | "changed"
  | "unread"
  | "composing"
  | "differs"
  | "still";
/** `at`: where the block is that was put in somewhere. Without it, it is where its first line has gone. */
export type Planned = { spec: TransactionSpec; at?: number } | { refused: Refusal };

/** `still` is not here: there is nothing to do, and nothing to say. */
export const refusalText: Record<Exclude<Refusal, "still">, string> = {
  front: "맨 위의 속성은 블록으로 다룰 수 없습니다.",
  frontMade: "노트의 첫 부분이 속성으로 읽히게 되어 바꾸지 않았습니다.",
  openFence: "닫히지 않은 코드 블록이 있어 바꾸지 않았습니다.",
  sameLine: "한 줄에 함께 있는 항목은 나눌 수 없습니다.",
  database: "데이터베이스는 복제할 수 없습니다.",
  summary: "Devbox가 다시 쓰는 ‘오늘 한 일’ 안에는 블록을 넣지 않고, 그 경계도 바꾸지 않습니다.",
  many: "블록 하나에서만 할 수 있습니다. 선택을 줄여 주세요.",
  changed: "블록의 글이 바뀌었습니다. 다시 선택해 주세요.",
  unread: "노트를 아직 읽는 중입니다. 잠시 뒤 다시 해 주세요.",
  composing: "글자를 입력하는 중이라 바꾸지 않았습니다. 입력을 마치고 다시 해 주세요.",
  differs: "다른 글의 뜻이 달라져 바꾸지 않았습니다. 원문에서 고쳐 주세요.",
};

/** So many blocks on either side of a change are read with it: what is beyond cannot be read otherwise. */
const BESIDE = 2;

/** The parts of the note to read again. Changes in one list, or close to each other, are in one part. */
function places(state: EditorState, set: ChangeSet): { from: number; to: number }[] | "unread" {
  const found: { from: number; to: number; seen: number }[] = [];
  let unread = false;
  set.iterChangedRanges((from, to) => {
    const last = found.at(-1);
    if (unread || (last && to <= last.seen)) return;
    const near = around(state, from, to, BESIDE);
    if (near === "unread") {
      unread = true;
      return;
    }
    const touched = near.findLast((unit) => unit.from <= to);
    const place = { from: near[0]?.from ?? from, to: near.at(-1)?.to ?? to, seen: touched?.to ?? to };
    if (last && place.from <= last.to) Object.assign(last, { to: Math.max(last.to, place.to), seen: place.seen });
    else found.push(place);
  });
  return unread ? "unread" : found;
}

/**
 * The change as one step to undo, when the note reads as it should then: `right` compares each part of the
 * note that is changed, with two blocks on either side, before and after. `from` is where the part begins.
 * `typed`: where an item begins that may come right below a text while it has none itself, as that is typed next.
 */
export function checked(
  state: EditorState,
  changes: ChangeSpec,
  userEvent: string,
  right: (before: string, after: string, from: number) => boolean,
  selection?: { anchor: number; head?: number },
  typed?: number,
): Planned {
  const { doc } = state;
  const set = state.changes(changes);
  // There would be no part to read again.
  if (set.empty) return { refused: "still" };
  const after = set.apply(doc);
  const body = frontEnd(doc);
  if (frontEnd(after) !== (body && set.mapPos(body, -1))) return { refused: "frontMade" };
  const parts = places(state, set);
  if (parts === "unread") return { refused: "unread" };
  for (const { from, to } of parts) {
    const before = doc.sliceString(from, to);
    const start = set.mapPos(from, -1);
    const now = after.sliceString(start, set.mapPos(to, 1));
    const spared = typed === undefined ? undefined : set.mapPos(typed, -1) - start;
    if (!right(before, now, from) || clashes(now, spared) > clashes(before)) return { refused: "differs" };
  }
  return {
    spec: {
      changes: set,
      selection,
      userEvent,
      // Typing right before or after would become one step with it.
      annotations: isolateHistory.of("full"),
      scrollIntoView: true,
    },
  };
}

/** The plan of the first try that goes well. Only a note that would read otherwise is worth another one. */
export function firstOf(tries: Iterable<() => Planned>): Planned {
  let planned: Planned = { refused: "differs" };
  for (const next of tries) {
    planned = next();
    if (!("refused" in planned) || planned.refused !== "differs") break;
  }
  return planned;
}

/** Text that a change takes out and puts in elsewhere: `at` tells where a place in it is then. */
export interface Carried {
  from: number;
  to: number;
  at(pos: number): number;
}

/** The selection after a change: each end stays at the letter it is at, and goes with the text that is carried. */
export function held(
  { doc, selection: { main } }: EditorState,
  set: ChangeSet,
  carried?: Carried,
): { anchor: number; head: number } {
  const at = (pos: number) => {
    if (carried && pos >= carried.from && pos <= carried.to) return carried.at(pos);
    const { from, to } = doc.lineAt(pos);
    return set.mapPos(pos, pos === to && pos > from ? -1 : 1);
  };
  return { anchor: at(main.anchor), head: at(main.head) };
}
