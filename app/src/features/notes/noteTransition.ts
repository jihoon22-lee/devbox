// Both actions can outlive this window's document (or start from a tree row with no document).
const pending = new Set<string>();

export async function runNoteTransition(path: string, action: () => Promise<boolean>): Promise<boolean> {
  if (pending.has(path)) return false;
  pending.add(path);
  try {
    return await action();
  } finally {
    pending.delete(path);
  }
}
