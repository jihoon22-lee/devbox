import { create } from "zustand";
import type { DocKey } from "../../rpc/gen/rpc";
import { keyId } from "./offlineJournal";

/** Documents being closed, handed over, trashed or replaced. Nothing opens them again meanwhile. */
export const useTransitions = create<{ busy: ReadonlySet<string> }>(() => ({ busy: new Set() }));
export const inTransition = (key: DocKey) => useTransitions.getState().busy.has(keyId(key));

/** Marks one document while `action` runs. `false` without running it when one is marked already. */
export async function runDocumentTransition(key: DocKey, action: () => Promise<boolean>): Promise<boolean> {
  const id = keyId(key);
  if (useTransitions.getState().busy.has(id)) return false;
  useTransitions.setState(({ busy }) => ({ busy: new Set(busy).add(id) }));
  try {
    return await action();
  } finally {
    useTransitions.setState(({ busy }) => ({ busy: new Set([...busy].filter((other) => other !== id)) }));
  }
}

export function useInTransition(key: DocKey): boolean {
  return useTransitions((state) => state.busy.has(keyId(key)));
}
