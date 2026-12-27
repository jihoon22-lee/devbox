import { create } from "zustand";
import type { ChatContent, QueuedInstruction } from "../../../rpc/gen/rpc";
import {
  composingDrafts,
  followEdits,
  otherEdits,
  type QueueEditing,
  sameEdit,
  storedEdits,
  storeEdit,
  useSending,
} from "../detail/drafts";
import { contentKey, contentOf, contentText, textKey } from "./content";
import type { Feed } from "./feed";

export type { QueueEditing };

/** The tasks whose edit was begun or written on in this window. The others it found as it was loaded. */
const own = new Set<string>();

/** One for each task. Stored beside the drafts, so that what was written is there again after a reload. */
export const useQueueEdits = create<{
  edits: Record<string, QueueEditing>;
  unsaved: Record<string, QueueEditing | undefined>;
  set(task: string, edit?: QueueEditing): void;
}>()((set, get) => ({
  edits: storedEdits(),
  unsaved: {},
  set: (task, edit) => {
    const { [task]: before, ...others } = get().edits;
    if (!edit && before) {
      const rest = otherEdits()[task];
      const next = rest && [storedEdits()[task], ...rest].find((row) => row && !sameEdit(row, before));
      if (next) {
        set({ edits: { ...others, [task]: next } });
        void storeEdit(task, undefined, before);
        return;
      }
    }
    // An edit begun in another window has no box here until this row is opened.
    const opening = edit && edit.instruction !== before?.instruction;
    const seen = opening ? storedEdits()[task] : before;
    // A second row must never take the only slot from unfinished writing, even after its window closed.
    const next = opening && seen && (seen.instruction === edit.instruction || isEdited(seen)) ? seen : edit;
    set({ edits: next ? { ...others, [task]: next } : others });
    if (edit) own.add(task);
    else own.delete(task);
    if (!sameEdit(next, seen)) {
      void storeEdit(task, next, seen).then((saved) => {
        if (get().edits[task] !== next) return;
        if (!saved && next) set({ unsaved: { ...get().unsaved, [task]: next } });
        else if (get().unsaved[task]) {
          const { [task]: _, ...unsaved } = get().unsaved;
          set({ unsaved });
        }
      });
    }
  },
}));

/** Whether something was written that is nowhere else. */
export const isEdited = (edit: QueueEditing) => contentKey(contentOf(edit)) !== edit.original;

/** Under which `useSending` holds the save of an edit, and `composingDrafts` its box. */
export const savingKey = (task: string, instruction: string) => `${task}/${instruction}`;

// What another window does to an edit that this one holds as it was stored is taken over, as with a draft. But one that
// is this window's own stays when the other one closes it or goes on with another instruction: the text may be nowhere
// else. An edit that was begun elsewhere is not shown.
followEdits((before, after) => {
  const { edits } = useQueueEdits.getState();
  const next = { ...edits };
  for (const [task, held] of Object.entries(edits)) {
    const now = after[task];
    const key = savingKey(task, held.instruction);
    if (!sameEdit(held, before[task]) || sameEdit(held, now)) continue;
    if (own.has(task) && now?.instruction !== held.instruction) {
      if (!storedEdits()[task]) storeEdit(task, held);
    } else if (!composingDrafts.has(key) && !useSending.getState().keys[key]) {
      if (now) next[task] = now;
      else delete next[task];
    }
  }
  useQueueEdits.setState({ edits: next });
});

/** Whether no other instruction can be edited now: what was written is nowhere else, or it is being saved. */
export function useEditLocked(task: string): boolean {
  const edited = useQueueEdits(({ edits: { [task]: edit } }) => !!edit && isEdited(edit));
  const saving = useSending(({ keys }) => {
    const edit = useQueueEdits.getState().edits[task];
    return !!edit && !!keys[savingKey(task, edit.instruction)];
  });
  return edited || saving;
}

export type EditPlace =
  /** It can be saved, over the row as it is now. */
  | { state: "open"; version: number }
  /** Another window edited it. */
  | { state: "changed"; version: number; content: ChatContent }
  /** `saved`: the edited text is in already, or nothing was edited that could be lost. The box closes. */
  | { state: "sending" | "unknown" | "sent" | "removed" | "checking" | "unsure" | "saved" };

/**
 * Where an instruction that is being edited is now. `gone`: what `Feed.gone` says of it. `sentText`: what went
 * out, as far as its row is held. A reservation can have been edited back to the
 * original text. Only pre-versioned drafts need the text-only comparison.
 */
export function editPlace(
  edit: QueueEditing,
  items: QueuedInstruction[],
  gone: ReturnType<Feed["gone"]>,
  sentText: string | undefined,
): EditPlace {
  const mine = contentOf(edit);
  const edited = isEdited(edit);
  const row = items.find((item) => item.id === edit.instruction);
  // Its own text, offered as an edited one, would go out twice.
  if (!edited && row?.state !== "queued" && row?.state !== "refused") return { state: "saved" };
  if (row) {
    const key = contentKey(row.content);
    // Also when it is on its way by now: offered again, the edited text would go out twice.
    if (edited && key === contentKey(mine)) return { state: "saved" };
    if (row.state === "sending" || row.state === "unknown") return { state: row.state };
    const { version, content } = row;
    const unchanged = key === edit.original && (edit.version === undefined || edit.version === version);
    return unchanged ? { state: "open", version } : { state: "changed", version, content };
  }
  switch (gone) {
    case "sent":
      return { state: sentText === textKey(contentText(mine), edit.images) ? "saved" : "sent" };
    case "notSent":
      return { state: "removed" };
    case "reading":
      return { state: "checking" };
    case "unsure":
      return { state: "unsure" };
  }
}

/** Those whose delivery is not confirmed wait for the user. The others stay in the order they go out in. */
export const queueOrder = (items: QueuedInstruction[]): QueuedInstruction[] => [
  ...items.filter((item) => item.state === "unknown"),
  ...items.filter((item) => item.state !== "unknown"),
];
