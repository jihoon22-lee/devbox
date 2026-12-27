import type { DocKey } from "../../../rpc/gen/rpc";
import { toDocKey, validCodeKey } from "./location";

const TOP_RESULTS = 5;
const WHITE_SPACE = /\p{White_Space}/u;

// Match Rust trim (NEL is whitespace, BOM is literal) in one pass over each edge.
export function trimFileQuery(text: string): string {
  let start = 0;
  let end = text.length;
  while (start < end && WHITE_SPACE.test(text.charAt(start))) start++;
  while (end > start && WHITE_SPACE.test(text.charAt(end - 1))) end--;
  return text.slice(start, end);
}

// Rust folds one code point at a time and keeps the first lowercase code point.
function foldForFileSearch(value: string): string {
  if (!/\P{ASCII}/u.test(value)) return value.toLowerCase();
  let folded = "";
  for (const char of value) {
    const [first] = char.toLowerCase();
    folded += first;
  }
  return folded;
}

export function rankFiles(text: string, files: DocKey[], recent: DocKey[], root: string) {
  const trimmed = trimFileQuery(text);
  const searching = !!trimmed;
  const limit = searching ? 100 : 50;
  let truncated = false;
  const byPath = new Map<string, DocKey>();
  // The daemon has already ranked fuzzy matches. A recent file must also be a hit to appear.
  for (const file of searching ? files : recent) {
    if (file.root !== root || byPath.has(file.path) || !validCodeKey(file)) continue;
    // Exactly reaching the cap is not truncation. Only another usable file counts.
    if (byPath.size === limit) {
      truncated = true;
      break;
    }
    byPath.set(file.path, toDocKey(file));
  }
  const ranked = [...byPath.values()];
  if (!searching || !recent.length) return { files: ranked, truncated };
  const known = new Set(recent.filter((file) => file.root === root).map((file) => file.path));
  const spaced = WHITE_SPACE.test(trimmed);
  const query = foldForFileSearch(trimmed);
  const keepOrder = (before: string, current: string) => {
    const folded = foldForFileSearch(before);
    if (folded === query || folded.slice(folded.lastIndexOf("/") + 1) === query) return true;
    // Keep literal phrases ahead of compact matches, allowing ties within either group.
    return spaced && folded.includes(query) && !foldForFileSearch(current).includes(query);
  };
  // Swap disjoint neighbors so even a run of recent hits can move a file by at most one place.
  for (let i = 1; i < ranked.length; i++) {
    // Recency must preserve the daemon's top five as a set.
    if (i === TOP_RESULTS) continue;
    const before = ranked[i - 1]!;
    const current = ranked[i]!;
    if (known.has(current.path) && !known.has(before.path) && !keepOrder(before.path, current.path)) {
      ranked[i - 1] = current;
      ranked[i] = before;
      i++;
    }
  }
  return { files: ranked, truncated };
}
