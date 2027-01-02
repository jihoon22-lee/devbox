import type { DocumentsStore } from "../features/documents/store";

import { cellsReady, finishCells, releaseCells } from "../features/notes/database/rowChanges";

interface Preparation {
  round: number;
  owner: symbol;
  prompt: AbortController;
  declined: boolean;
  preparing: boolean;
  acquired: boolean;
}

/** Only the durable document work must finish before rollback. An IPC reply can be lost forever. */
export function createQuitPreparation(
  documents: Pick<DocumentsStore, "prepareWindowClose" | "cancelWindowClose"> &
    Partial<Pick<DocumentsStore, "abortWindowClose">>,
  ack: (round: number, safe: boolean) => Promise<unknown>,
  blocked: () => void,
  ask?: (signal: AbortSignal) => Promise<boolean> | undefined,
  ready?: () => boolean,
) {
  let active: Preparation | undefined;
  let latest = 0;
  function release(own: Preparation) {
    if (active !== own) return;
    active = undefined;
    releaseCells(own.owner);
    if (own.acquired) documents.cancelWindowClose(own.owner);
  }
  function cancel(round: number) {
    if (!Number.isSafeInteger(round) || round <= 0) return;
    latest = Math.max(latest, round);
    const own = active;
    if (own?.round !== round || own.prompt.signal.aborted) return;
    own.prompt.abort();
    if (own.preparing) documents.abortWindowClose?.(own.owner);
    else release(own);
    if (!own.declined) blocked();
  }
  return {
    async prepare(round: number) {
      // A delayed prepare cannot revive a cancelled or previously refused round.
      if (!Number.isSafeInteger(round) || round <= latest) return;
      latest = round;
      if (active) {
        await ack(round, false).catch(() => {});
        return;
      }
      const own: Preparation = {
        round,
        owner: Symbol(),
        prompt: new AbortController(),
        declined: false,
        preparing: false,
        acquired: false,
      };
      active = own;
      const { signal } = own.prompt;
      try {
        const asking = ask?.(signal);
        if (asking && !(await asking)) {
          if (signal.aborted) return;
          // Mark a refusal before the ACK: the native rollback can arrive first.
          own.declined = true;
          await ack(round, false);
          return;
        }
        if (signal.aborted) return;
        const cells = finishCells(own.owner);
        if (cells && !(await cells)) {
          if (signal.aborted) return;
          own.declined = true;
          blocked();
          await ack(round, false);
          return;
        }
        if (signal.aborted) return;
        own.preparing = true;
        try {
          own.acquired = await documents.prepareWindowClose(undefined, own.owner);
        } catch (error) {
          // An exception can leave a partially prepared window. Its owner alone can reopen it.
          documents.cancelWindowClose(own.owner);
          throw error;
        } finally {
          own.preparing = false;
          if (signal.aborted) release(own);
        }
        if (signal.aborted) return;
        if (own.acquired && (!cellsReady() || (ready && !ready()))) {
          documents.cancelWindowClose(own.owner);
          own.acquired = false;
        }
        await ack(round, own.acquired);
        if (!signal.aborted && !own.acquired) blocked();
      } catch {
        if (signal.aborted) return;
        blocked();
        await ack(round, false).catch(() => {});
      } finally {
        if (!own.acquired) releaseCells(own.owner);
      }
    },
    cancel,
    dispose() {
      if (active) cancel(active.round);
    },
  };
}
