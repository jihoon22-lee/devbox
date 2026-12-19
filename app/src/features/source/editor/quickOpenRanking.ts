import type { DocKey } from "../../../rpc/gen/rpc";
import { toDocKey, validCodeKey } from "./location";

const TOP_RESULTS = 5;

export function rankFiles(text: string, files: DocKey[], recent: DocKey[], root: string): DocKey[] {
  const query = text.trim().toLowerCase();
  const searching = !!query;
  const byPath = new Map<string, DocKey>();
  // The daemon has already ranked fuzzy matches. A recent file must also be a hit to appear.
  for (const file of searching ? files : recent) {
    if (file.root === root && validCodeKey(file)) byPath.set(file.path, toDocKey(file));
    if (byPath.size === (searching ? 100 : 50)) break;
  }
  const ranked = [...byPath.values()];
  if (!searching || !recent.length) return ranked;
  const known = new Set(recent.filter((file) => file.root === root).map((file) => file.path));
  const exact = (path: string) => {
    const folded = path.toLowerCase();
    return folded === query || folded.slice(folded.lastIndexOf("/") + 1) === query;
  };
  // Swap disjoint neighbors so even a run of recent hits can move a file by at most one place.
  for (let i = 1; i < ranked.length; i++) {
    // Recency must preserve the daemon's top five as a set.
    if (i === TOP_RESULTS) continue;
    const before = ranked[i - 1]!;
    const current = ranked[i]!;
    if (known.has(current.path) && !known.has(before.path) && !exact(before.path)) {
      ranked[i - 1] = current;
      ranked[i] = before;
      i++;
    }
  }
  return ranked;
}
