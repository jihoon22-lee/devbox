import type { DocKey } from "../../rpc/gen/rpc";
import { targetsIn } from "../../workbench/layout";
import { useWorkbench } from "../../workbench/store";
import { movedKey } from "../documents/effects";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { readWorkspace, useWorkspace, writeWorkspace } from "../projects/workspace";
import { type FilePosition, validPosition } from "./editor/position";
import { readFileTabs, relative } from "./editor/workspace";
import { saveRecent, useSource } from "./store";

// The cursor and the scroll of each project file, in one record for each project with the latest first.
const LIMIT = 64;
/** A record over 32,768 characters is removed whole, so the oldest files leave before that. */
const SPACE = 32_000;
type Row = { path: string } & FilePosition;

// These values change on almost every keystroke. Keep them outside reactive state and coalesce the writes.
const live = new Map<string, FilePosition>();
const presented = new Map<string, string>();
const pending = new Set<string>();
let timer: ReturnType<typeof setTimeout> | undefined;
let bound = false;

const projectOf = (root: string) => (root.startsWith("project:") ? root.slice(8) : undefined);
const closing = () => useDocuments.getState().windowClosing;
const origin: FilePosition = { head: 0, top: 0, left: 0 };

function record(root: string): Row[] | undefined {
  const saved = readWorkspace(root.slice(8), "views");
  if (!saved || typeof saved !== "object" || !("files" in saved) || !Array.isArray(saved.files)) return;
  return saved.files.slice(0, LIMIT).flatMap((item) => {
    const view = validPosition(item);
    const path = (item as { path?: unknown } | null)?.path;
    return view && typeof path === "string" && relative({ root, path }) ? [{ path, ...view }] : [];
  });
}
/** The record of the project; before there is one, the positions of the tabs 1.0.5 saved. */
function rows(root: string): Row[] {
  const saved = record(root);
  if (saved) return saved;
  const old = readFileTabs(root);
  const active = old.tabs.filter((tab) => old.active.includes(tab.id));
  return [...active, ...old.tabs.filter((tab) => !active.includes(tab))].flatMap((tab) =>
    tab.view ? [{ path: tab.key.path, ...tab.view }] : [],
  );
}
function write(root: string, files: Row[], mode: "update" | "upsert") {
  let space = SPACE;
  let count = 0;
  for (const row of files.slice(0, LIMIT)) {
    space -= JSON.stringify(row).length + 1;
    if (space < 0) break;
    count++;
  }
  writeWorkspace(root.slice(8), "views", { files: files.slice(0, count) }, mode);
}
/** Puts these files at the front of the record, the last one first. */
function put(root: string, changed: Row[], mode: "update" | "upsert") {
  const paths = new Set(changed.map((row) => row.path));
  write(root, [...changed.reverse(), ...rows(root).filter((row) => !paths.has(row.path))], mode);
}

function current(key: DocKey): FilePosition | undefined {
  const known = live.get(keyId(key));
  if (known) return known;
  const row = rows(key.root).find((row) => row.path === key.path);
  return row && { head: row.head, top: row.top, left: row.left };
}

function flush() {
  clearTimeout(timer);
  timer = undefined;
  const roots = new Map<string, Row[]>();
  for (const id of pending) {
    const [root, path] = JSON.parse(id) as [string, string];
    const view = live.get(id);
    if (view) roots.set(root, [...(roots.get(root) ?? []), { path, ...view }]);
  }
  pending.clear();
  // Another window can remove the record before the project refresh reaches us.
  for (const [root, changed] of roots) put(root, changed, "update");
}

/** A drawn file pane: the record of its project exists from now on, so that the later writes reach it. */
export function rememberPosition(key: DocKey): void {
  // A file is drawn under the old name again: the next such rename is a new one.
  forgetRename((r) => under(key, r.from));
  if (!bound || closing() || !projectOf(key.root) || !relative(key)) return;
  put(key.root, [{ path: key.path, ...(current(key) ?? origin) }], "upsert");
}

export function savedPosition(key: DocKey, instance: string): { value?: FilePosition; initial: boolean } | undefined {
  if (!bound || !projectOf(key.root)) return;
  const id = keyId(key);
  const initial = presented.get(id) !== instance;
  presented.set(id, instance);
  return { value: current(key), initial };
}

export function recordPosition(key: DocKey, change: Partial<FilePosition>): void {
  if (!bound || closing() || !projectOf(key.root) || !relative(key)) return;
  const prior = current(key) ?? origin;
  const next = { ...prior, ...change };
  live.set(keyId(key), next);
  if (next.head === prior.head && next.top === prior.top && next.left === prior.left) return;
  pending.add(keyId(key));
  timer ??= setTimeout(flush, 300);
}

/** The pane of the file closed, or a preview tab shows another file now. */
export function forgetPosition(key: DocKey): void {
  if (!projectOf(key.root)) return;
  // Nothing moved there is left to protect from a later report.
  forgetRename((r) => under(key, r.to));
  const id = keyId(key);
  live.delete(id);
  presented.delete(id);
  pending.delete(id);
  const { locations, checks } = useSource.getState();
  const { [id]: location, ...otherLocations } = locations;
  const { [id]: check, ...otherChecks } = checks;
  if (location || check !== undefined) useSource.setState({ locations: otherLocations, checks: otherChecks });
  if (!bound || closing()) return;
  const files = rows(key.root);
  if (files.some((row) => row.path === key.path))
    write(
      key.root,
      files.filter((row) => row.path !== key.path),
      record(key.root) ? "update" : "upsert",
    );
}

// One rename is reported by more than one listener, and a folder also by each open document in it. No report
// may clear from the new name what an earlier one of the same rename moved there.
type Rename = { from: DocKey; to: DocKey };
const renames = new Map<string, Rename>();
/** Whether `part` is what `whole` does to one of its files or folders, or the same rename. */
function covers(whole: Rename, part: Rename): boolean {
  const to = movedKey(part.from, whole.from, whole.to);
  return !!to && keyId(to) === keyId(part.to);
}
/** Whether `key` is `top` or lies in the folder `top`. */
const under = (key: DocKey, top: DocKey) => !!movedKey(key, top, top);
const overlaps = (a: DocKey, b: DocKey) => under(a, b) || under(b, a);
function forgetRename(matches: (rename: Rename) => boolean) {
  for (const [id, rename] of renames) if (matches(rename)) renames.delete(id);
}
/** For tests: a run of the app in which nothing was renamed yet. */
export function resetRenames(): void {
  renames.clear();
}

/**
 * `values` under the new names, or nothing when they stay. What is `stale` was known under the new name before,
 * belonged to another file and goes, moved or not.
 */
function renamed<T>(
  values: [string, T][],
  from: DocKey,
  to: DocKey,
  stale: (key: DocKey) => boolean,
): [string, T][] | undefined {
  const moved = new Map<string, T>();
  const rest = values.filter(([id, value]) => {
    const [root, path] = JSON.parse(id) as [string, string];
    const next = movedKey({ root, path }, from, to);
    if (next) moved.set(keyId(next), value);
    return !next && !stale({ root, path });
  });
  return rest.length < values.length ? [...rest.filter(([id]) => !moved.has(id)), ...moved] : undefined;
}

/** A renamed file or folder takes its positions, recent files and waiting lines to the new path. */
export function movePaths(from: DocKey, to: DocKey): void {
  if (!projectOf(from.root) || to.root !== from.root) return;
  const rename = { from, to };
  const known = [...renames.values()];
  const first = !known.some((other) => covers(other, rename));
  const moved = known.filter((other) => covers(rename, other));
  if (first) {
    // Another rename of one of these names makes the earlier one new again when it comes back.
    forgetRename((r) => !covers(rename, r) && [r.from, r.to].some((key) => overlaps(key, from) || overlaps(key, to)));
    renames.set(JSON.stringify([from.root, from.path, to.path]), rename);
  }
  const stale = (key: DocKey) => first && under(key, to) && !moved.some((part) => under(key, part.to));
  for (const map of [live, presented] as Map<string, unknown>[]) {
    const next = renamed([...map], from, to, stale);
    if (!next) continue;
    map.clear();
    for (const [id, value] of next) map.set(id, value);
  }
  const waiting = renamed(
    [...pending].map((id): [string, true] => [id, true]),
    from,
    to,
    stale,
  );
  if (waiting) {
    pending.clear();
    for (const [id] of waiting) pending.add(id);
  }
  const { locations, recent } = useSource.getState();
  const lines = renamed(Object.entries(locations), from, to, stale);
  if (lines) useSource.setState({ locations: Object.fromEntries(lines) });
  const names = recent.map((key) => movedKey(key, from, to));
  const taken = new Set(names.flatMap((key) => (key ? [keyId(key)] : [])));
  const kept = recent.flatMap((key, index) => names[index] ?? (taken.has(keyId(key)) || stale(key) ? [] : [key]));
  if (names.some(Boolean) || kept.length < recent.length) saveRecent(kept);
  if (!bound || closing()) return;
  const files = rows(from.root);
  const next = renamed(
    files.map((row): [string, Row] => [keyId({ root: from.root, path: row.path }), row]),
    from,
    to,
    stale,
  );
  if (!next) return;
  write(
    from.root,
    next.map(([id, row]) => ({ ...row, path: (JSON.parse(id) as [string, string])[1] })),
    record(from.root) ? "update" : "upsert",
  );
}

/** SourceSession calls this in the main window only. A popout neither reads nor writes positions. */
export function bindPositions(): () => void {
  bound = true;
  const preference = useWorkspace.subscribe((now, before) => {
    if (now.enabled === before.enabled) return;
    pending.clear();
    if (!now.enabled || now.unavailable) return;
    // Only an explicit opt-in makes records again for the files that stayed open while it was off.
    for (const tab of useWorkbench.getState().layout.tabs)
      for (const target of targetsIn(tab.root)) if (target.kind === "document") rememberPosition(target);
  });
  const documents = useDocuments.subscribe((now, before) => {
    if (now.windowClosing && !before.windowClosing) flush();
  });
  const hidden = () => {
    if (document.hidden) flush();
  };
  window.addEventListener("pagehide", flush);
  document.addEventListener("visibilitychange", hidden);
  return () => {
    preference();
    documents();
    window.removeEventListener("pagehide", flush);
    document.removeEventListener("visibilitychange", hidden);
    flush();
    live.clear();
    presented.clear();
    renames.clear();
    bound = false;
  };
}
