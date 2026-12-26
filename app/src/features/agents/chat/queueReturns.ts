import { useEffect } from "react";
import type { QueueChange, QueuedInstruction } from "../../../rpc/gen/rpc";
import { useSending } from "../detail/drafts";
import { contentText } from "./content";
import type { Feed } from "./feed";
import { askedHere, asRpcError, intoDraft, returned, returning, returns, unanswered } from "./submission";
import { useFates } from "./useFeed";

/** Instructions this window still waits for the answer about, which settles their texts. */
const waiting = new Set<string>();

/** Puts a text that was taken back into the draft, once. */
export function restore(task: string, instruction: string): void {
  const back = returned(task, instruction);
  if (back) intoDraft(task, back.text, back.command, back.images);
}

/** Takes an instruction out of the queue and puts its text into the draft. Errors are thrown on. */
export async function takeBack(
  task: string,
  { id, state, version, content }: QueuedInstruction,
  change: (next: QueueChange) => Promise<unknown>,
): Promise<void> {
  // An earlier try whose answer was lost may be what took the row away.
  const triedBefore = returns(task).some(({ instruction }) => instruction === id);
  // Kept first: once the daemon withdraws it, the text is nowhere else.
  returning(
    task,
    id,
    contentText(content),
    content.type === "command" ? content.name : undefined,
    content.type === "text" ? content.images : undefined,
  );
  waiting.add(id);
  try {
    await change(
      state === "unknown"
        ? { type: "settle", instruction: id, delivered: false }
        : { type: "remove", instruction: id, version },
    );
    restore(task, id);
  } catch (failed) {
    const error = asRpcError(failed);
    if (!unanswered(error) && !triedBefore) returned(task, id);
    throw error;
  } finally {
    waiting.delete(id);
  }
}

/**
 * Does something else with an instruction than taking it back. Its text is kept until the daemon took that: a refusal
 * may mean that an earlier try to take it back, whose answer was lost, did arrive.
 */
export async function changeInstead<T>(task: string, instruction: string, change: () => Promise<T>): Promise<T> {
  waiting.add(instruction);
  try {
    const done = await change();
    returned(task, instruction);
    return done;
  } finally {
    waiting.delete(instruction);
  }
}

/**
 * Settles the texts whose taking back or sending had no answer, once their rows are not in the queue, and answers
 * those that are nowhere else, for the user to decide about once their `fate` is read. `settled`: what was said about
 * the lost answer no longer holds.
 */
export function useLostReturns(feed: Feed, items: QueuedInstruction[], settled: () => void) {
  const { id } = feed;
  // An instruction whose answer was lost may have put its text there. The storage tells nobody.
  useSending(({ keys }) => keys[id]);
  const listed = new Set(items.map((item) => item.id));
  const left = returns(id).filter(({ instruction }) => !listed.has(instruction) && !waiting.has(instruction));
  const fates = useFates(
    feed,
    left.map(({ instruction }) => instruction),
  );
  const away = left.map((entry, index) => ({ ...entry, fate: fates[index]! }));
  // A row that left the list after a lost answer: what became of it decides where its text goes.
  useEffect(() => {
    for (const { instruction, fate } of away) {
      if (fate === "notSent" && askedHere(instruction)) restore(id, instruction);
      else if (fate === "sent") returned(id, instruction);
      else continue;
      settled();
    }
  });
  // Shown instead: what is still being read, what this window cannot tell, and what another window asked for, whose
  // draft the text is meant for. That window may be closed by now.
  return away.filter(({ instruction, fate }) => fate !== "sent" && !(fate === "notSent" && askedHere(instruction)));
}
