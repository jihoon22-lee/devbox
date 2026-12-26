import type { TreeItem } from "../../rpc/gen/rpc";
import { folderOf, stem } from "./notePaths";
import type { TreeRow } from "./treeRows";

export type ListGroup = "favorites" | "recent" | "folders";

/** One row of the single virtual list on the folders tab. */
export type ListRow =
  | { kind: "group"; id: ListGroup; label: string; open: boolean }
  | { kind: "note"; group: "favorites" | "recent"; path: string; title: string; folder: string; gone: boolean }
  | { kind: "more"; count: number }
  | ({ kind: "tree" } & TreeRow);

export interface ListInput {
  items: TreeItem[];
  tree: TreeRow[];
  /** The listed paths known to be gone (`lostPaths`). */
  lost: ReadonlySet<string>;
  favorites: string[];
  recent: string[];
  closed: ReadonlySet<ListGroup>;
  allRecent: boolean;
}

/**
 * The listed paths a whole tree does not show. `undefined` while the tree cannot tell: not there, being
 * read, cut, or incomplete.
 */
export function lostPaths(
  tree: { items: TreeItem[]; truncated: boolean; incomplete: boolean } | undefined,
  reading: boolean,
  listed: string[],
): ReadonlySet<string> | undefined {
  if (!tree || reading || tree.truncated || tree.incomplete) return undefined;
  const files = new Set(tree.items.filter((item) => !item.dir).map((item) => item.path));
  return new Set(listed.filter((path) => !files.has(path)));
}

const FEW_RECENT = 5;
const LABEL = { favorites: "즐겨찾기", recent: "최근", folders: "폴더" } as const;

export function listRows({ items, tree, lost, favorites, recent, closed, allRecent }: ListInput): ListRow[] {
  const folders: ListRow[] = tree.map((row) => ({ kind: "tree", ...row }));
  if (!favorites.length && !recent.length) return folders;
  const titles = new Map(items.filter((item) => !item.dir).map((item) => [item.path, item.title.trim()]));
  const note = (group: "favorites" | "recent", path: string): ListRow => ({
    kind: "note",
    group,
    path,
    title: titles.get(path) || stem(path),
    folder: folderOf(path),
    gone: lost.has(path),
  });
  const group = (id: ListGroup, rows: ListRow[]): ListRow[] => [
    { kind: "group", id, label: LABEL[id], open: !closed.has(id) },
    ...(closed.has(id) ? [] : rows),
  ];
  const shown = allRecent ? recent : recent.slice(0, FEW_RECENT);
  const more = recent.length - shown.length;
  return [
    ...group(
      "favorites",
      favorites.map((path) => note("favorites", path)),
    ),
    ...group("recent", [
      ...shown.map((path) => note("recent", path)),
      ...(more ? [{ kind: "more" as const, count: more }] : []),
    ]),
    ...group("folders", folders),
  ];
}
