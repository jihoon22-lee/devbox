import { create } from "zustand";

/** What the commit box holds. Kept together: a message without its amend choice would make a new commit. */
export type CommitDraft = { message: string; amend: boolean; push: boolean };

export const emptyCommitDraft: Readonly<CommitDraft> = { message: "", amend: false, push: false };

export const useCommitDrafts = create<{
  entries: Record<string, CommitDraft>;
  edit: (key: string, patch: Partial<CommitDraft>) => void;
  committed: (key: string, message: string) => void;
}>((set, get) => ({
  entries: {},
  edit(key, patch) {
    set({ entries: { ...get().entries, [key]: { ...emptyCommitDraft, ...get().entries[key], ...patch } } });
  },
  committed(key, message) {
    // What was typed while the commit ran is not the committed text.
    if (get().entries[key]?.message === message) get().edit(key, { message: "", amend: false });
  },
}));
