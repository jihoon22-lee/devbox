import { useState } from "react";
import { lostPaths } from "./listRows";
import type { WholeTree } from "./useNoteTree";

const NONE: ReadonlySet<string> = new Set();

/**
 * The favourite and recent paths that are gone. Each tree is judged once, when it can tell: what it found
 * stays until the next such tree, so nothing flickers while the tree is read again, and a path that enters
 * the lists afterwards (a rename, a new note) is not measured against a tree older than itself. A tree that
 * cannot tell what is gone still tells what is there.
 */
export function useLostPaths(
  tree: WholeTree | undefined,
  reading: boolean,
  vault: string | undefined,
  listed: string[],
): ReadonlySet<string> {
  const [judged, setJudged] = useState<{ tree?: WholeTree; vault?: string; lost: ReadonlySet<string> }>({ lost: NONE });
  if (vault && (judged.tree !== tree || judged.vault !== vault)) {
    const lost = lostPaths(tree, reading, listed);
    if (lost) setJudged({ tree, vault, lost });
    else if (judged.vault === vault) {
      const found = tree?.items.filter((item) => !item.dir && judged.lost.has(item.path));
      if (found?.length) {
        const there = new Set(found.map((item) => item.path));
        setJudged({ ...judged, lost: new Set([...judged.lost].filter((path) => !there.has(path))) });
      }
    }
  }
  return judged.vault === vault ? judged.lost : NONE;
}
