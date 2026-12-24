import { create } from "zustand";
import type { ChatContent, QueuedInstruction } from "../../../rpc/gen/rpc";
import { useSending } from "../detail/drafts";
import { contentKey, contentOf, contentText } from "./content";
import type { Feed } from "./feed";

/** A reserved instruction that is being edited. `original`: the `contentKey` it had as the edit began. */
export interface QueueEditing {
  instruction: string;
  original: string;
  text: string;
  /** The command it was reserved as. */
  command?: string;
}

/** One for each task, in this window's memory only: a hidden tab keeps what was written. */
export const useQueueEdits = create<{
  edits: Record<string, QueueEditing>;
  set(task: string, edit?: QueueEditing): void;
}>()((set) => ({
  edits: {},
  set: (task, edit) =>
    set(({ edits: { [task]: _, ...others } }) => ({ edits: edit ? { ...others, [task]: edit } : others })),
}));

/** Whether something was written that is nowhere else. */
export const isEdited = (edit: QueueEditing) => contentKey(contentOf(edit)) !== edit.original;

/** Under which `useSending` holds the save of an edit. */
export const savingKey = (task: string, instruction: string) => `${task}/${instruction}`;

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
 * out, as far as its row is held. Texts are compared, not versions: one that was to go out and came back has
 * another version and the same text.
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
    return key === edit.original ? { state: "open", version } : { state: "changed", version, content };
  }
  switch (gone) {
    case "sent":
      return { state: sentText === contentText(mine) ? "saved" : "sent" };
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
