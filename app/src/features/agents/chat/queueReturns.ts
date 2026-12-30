import { useEffect, useMemo, useSyncExternalStore } from "react";
import type { QueueChange, QueuedInstruction } from "../../../rpc/gen/rpc";
import { composingDrafts, sharedDraft, useDrafts, useSending } from "../detail/drafts";
import { subscribeDraftSaved, writing } from "../detail/writing";
import { contentText } from "./content";
import type { Feed } from "./feed";
import { persistedImages, useParts } from "./parts/parts";
import { askedHere, asRpcError, checkReturn, intoDraft, returned, returns, saveReturn, unanswered } from "./submission";
import { subscribeSubmissions } from "./submitAttempts";
import { type Back, checkedBook, type Recovery, read, sameBody, sameRecovery } from "./submitBook";
import { useFates } from "./useFeed";

/** Instructions this window still waits for the answer about, which settles their texts. */
const waiting = new Set<string>();

export class ReturnStorage extends Error {}

/** Never consume the recovery copy until both the draft and the images reached storage. */
export function restore(task: string, instruction: string, expected?: Recovery) {
  if (!expected || askedHere(expected)) checkReturn(instruction);
  return writing(() => {
    const book = checkedBook();
    if (!book) return false;
    const back = returns(task, book).find((row) => row.instruction === instruction);
    if (!back || (expected && !sameRecovery(back, expected))) return true;
    if (composingDrafts.has(task)) return false;
    if (!intoDraft(task, back.text, back.command, back.images)) return false;
    if (sharedDraft(task) !== "same" || !persistedImages(task, back.images ?? [])) return false;
    return !!returned(task, instruction, back, book);
  });
}

/** Takes an instruction out of the queue and puts its text into the draft. Errors are thrown on. */
export async function takeBack(
  task: string,
  { id, state, version, content }: QueuedInstruction,
  change: (next: QueueChange) => Promise<unknown>,
): Promise<void> {
  // An earlier try whose answer was lost may be what took the row away.
  const backed = await writing(() => {
    // A pending submission may carry an older copy of a row edited since.
    // Only another withdrawal can own a competing recovery copy.
    const book = checkedBook();
    if (!book) return;
    const prior = book.back.find((row) => row.task === task && row.instruction === id);
    const owner = crypto.randomUUID();
    const text = contentText(content);
    const command = content.type === "command" ? content.name : undefined;
    const images = content.type === "text" ? content.images : undefined;
    const copy = { instruction: id, text, command, images, owner };
    if (prior && !sameBody(prior, copy))
      throw new ReturnStorage("결과 확인 필요. 먼저 보관한 글과 전송 예약이 다릅니다. 대화와 예약 목록을 확인하세요.");
    return saveReturn(task, copy, book) ? { triedBefore: !!prior, copy } : undefined;
  });
  if (!backed) throw new ReturnStorage("전송 예약을 저장하지 못했습니다. 저장 공간을 확인한 뒤 다시 시도하세요.");
  waiting.add(id);
  try {
    await change(
      state === "unknown"
        ? { type: "settle", instruction: id, delivered: false }
        : { type: "remove", instruction: id, version },
    );
    if (!(await restore(task, id, backed.copy)))
      throw new ReturnStorage("결과 확인 필요. 초안에 저장하지 못해 예약한 글을 따로 보관했습니다.");
  } catch (failed) {
    if (failed instanceof ReturnStorage) throw failed;
    const error = asRpcError(failed);
    if (!unanswered(error) && !backed.triedBefore) await writing(() => returned(task, id, backed.copy));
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
    // The daemon can apply this change and then accept a withdrawal from a
    // different window before our reply arrives. Only settle the old copy.
    const book = await writing(checkedBook);
    if (!book) throw new ReturnStorage("전송 예약을 확인하지 못했습니다. 저장 공간을 확인한 뒤 다시 시도하세요.");
    const prior = book.back.find((row) => row.task === task && row.instruction === instruction);
    const done = await change();
    if (prior) await writing(() => returned(task, instruction, prior));
    return done;
  } finally {
    waiting.delete(instruction);
  }
}

/** Reads can return fresh objects even for an unrelated receipt or lease.
 * Keep the same snapshot until this task's copies or their owners change. */
function recoveryStore(task: string) {
  let last: Recovery[] = [];
  let watchesDraft = false;
  let needsSavedCopy = false;
  const hasCopy = (row: { task: string; copy?: Back }) => row.task === task && !!row.copy;
  const snapshot = () => {
    const book = read();
    // A copy can be absent from the visible rows because the draft already holds it.
    const stopped = !!book.stops?.some(hasCopy);
    watchesDraft = stopped || book.sent.some(hasCopy);
    // Only these copies need proof that the matching draft and images reached storage.
    needsSavedCopy = stopped || (watchesDraft && book.sent.some((row) => row.unresolved === 0 && hasCopy(row)));
    const rows = returns(task, book);
    if (
      rows.length !== last.length ||
      rows.some((row, i) => row.instruction !== last[i]!.instruction || !sameRecovery(row, last[i]!))
    )
      last = rows;
    return last;
  };
  const subscribe = (run: () => void) => {
    const submissions = subscribeSubmissions(run);
    const saved = subscribeDraftSaved((id) => {
      if (id === task && needsSavedCopy) run();
    });
    const drafts = useDrafts.subscribe((now, before) => {
      if (watchesDraft && now.revisions[task] !== before.revisions[task]) run();
    });
    const parts = useParts.subscribe((now, before) => {
      if (needsSavedCopy && now.parts[task]?.images !== before.parts[task]?.images) run();
    });
    return () => {
      submissions();
      saved();
      drafts();
      parts();
    };
  };
  return { snapshot, subscribe };
}

/**
 * Settles the texts whose taking back or sending had no answer, once their rows are not in the queue, and answers
 * those that are nowhere else, for the user to decide about once their `fate` is read. `settled`: what was said about
 * the lost answer no longer holds.
 */
export function useLostReturns(feed: Feed, items: QueuedInstruction[], settled: (saved: boolean) => void) {
  const { id } = feed;
  // A storage event can be late. Read the current copies, including on subscription.
  const store = useMemo(() => recoveryStore(id), [id]);
  const rows = useSyncExternalStore(store.subscribe, store.snapshot);
  // A local send can finish without changing its recovery copy.
  useSending(({ keys }) => keys[id]);
  const listed = new Set(items.map((item) => item.id));
  const left = rows.filter(({ instruction }) => !listed.has(instruction) && !waiting.has(instruction));
  const fates = useFates(
    feed,
    left.map(({ instruction }) => instruction),
  );
  const away = left.map((entry, index) => ({ ...entry, fate: fates[index]! }));
  // A row that left the list after a lost answer: what became of it decides where its text goes.
  useEffect(() => {
    for (const entry of away) {
      const { instruction, fate } = entry;
      if (!entry.notSent && fate === "notSent" && askedHere(entry))
        void restore(id, instruction, entry).then((ok) => settled(!!ok));
      else if (fate === "sent")
        void writing(() => returned(id, instruction, entry)).then((row) => {
          if (row) settled(true);
        });
    }
  });
  // Shown instead: what is still being read, what this window cannot tell, and what another window asked for, whose
  // draft the text is meant for. That window may be closed by now.
  return away.filter(
    (entry) => entry.fate !== "sent" && !(!entry.notSent && entry.fate === "notSent" && askedHere(entry)),
  );
}
