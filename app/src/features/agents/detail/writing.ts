// Every task shares the same storage values. Keep the lock only over the
// synchronous read/modify/write, never over a dialog, a file read or an RPC.
const NAME = "devbox.agentDrafts";
let inside = false;
export const writingNow = () => inside;

/** No result when this window cannot take the shared lock. Never proceed
 * with a destructive action in that case. Nested store actions run inline. */
export async function writing<T>(change: () => T): Promise<T | undefined> {
  if (inside) return change();
  let entered = false;
  try {
    return await navigator.locks.request(NAME, () => {
      entered = true;
      inside = true;
      try {
        return change();
      } finally {
        inside = false;
      }
    });
  } catch (error) {
    if (entered) throw error;
    return undefined;
  }
}

/** A local edit can already be on screen when it finally reaches storage.
 * Storage events only notify other windows. */
const saved = new Set<(task: string) => void>();
export function subscribeDraftSaved(run: (task: string) => void) {
  saved.add(run);
  return () => {
    saved.delete(run);
  };
}
export function draftSaved(task: string) {
  for (const run of saved) run(task);
}
