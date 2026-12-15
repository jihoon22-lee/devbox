import type { DocKey } from "../../../rpc/gen/rpc";
import { keyId } from "../../documents/offlineJournal";
import { readWorkspace, writeWorkspace } from "../../projects/workspace";
import { validCodeKey } from "./location";
import { type FilePosition, validPosition } from "./position";
import { emptyTabs, type Tabs } from "./tabs";

const limit = 64;

function relative(key: DocKey) {
  return validCodeKey(key) && !/^[A-Za-z]:|[\\\p{Cc}]/u.test(key.path);
}

export function readFileTabs(root: string): Tabs {
  const layout = emptyTabs();
  if (!root.startsWith("project:")) return layout;
  const saved = readWorkspace(root.slice(8), "files");
  if (!saved || typeof saved !== "object" || !("tabs" in saved) || !Array.isArray(saved.tabs)) return layout;
  const paths = new Set<string>();
  const previews = new Set<number>();
  for (const item of saved.tabs.slice(0, limit)) {
    if (!item || typeof item !== "object") continue;
    const row = item as Record<string, unknown>;
    const group = row.group;
    if ((group !== 0 && group !== 1) || typeof row.path !== "string" || typeof row.pinned !== "boolean") continue;
    const key = { root, path: row.path };
    if (!relative(key) || paths.has(key.path)) continue;
    paths.add(key.path);
    const id = keyId(key);
    const pinned = row.pinned || previews.has(group);
    if (!pinned) previews.add(group);
    layout.tabs.push({ key, id, pinned, group, restored: true, view: validPosition(row.view) });
    if (row.active === true) layout.active[group] ??= id;
  }
  for (const group of [0, 1] as const) layout.active[group] ??= layout.tabs.find((t) => t.group === group)?.id;
  layout.group = "group" in saved && saved.group === 1 ? 1 : 0;
  if (!layout.active[layout.group]) layout.group = layout.active[0] ? 0 : 1;
  return layout;
}

export function saveFileTabs(
  root: string,
  layout: Tabs,
  positions?: ReadonlyMap<string, FilePosition>,
  mode: "update" | "upsert" = "upsert",
) {
  if (!root.startsWith("project:")) return;
  // Prioritize the visible editors, then newer tabs. Preserve the displayed order.
  const entries = layout.tabs.flatMap((t, index) =>
    t.key.root === root && relative(t.key)
      ? [
          {
            index,
            path: t.key.path,
            group: t.group,
            pinned: t.pinned,
            active: layout.active[t.group] === t.id,
            view: validPosition(positions?.get(t.id) ?? t.view),
          },
        ]
      : [],
  );
  entries.sort((a, b) => Number(b.active) - Number(a.active) || b.index - a.index);
  let space = 32_000;
  const selected: typeof entries = [];
  for (const entry of entries) {
    const size = JSON.stringify(entry).length + 1;
    if (size > space) continue;
    selected.push(entry);
    space -= size;
    if (selected.length === limit) break;
  }
  const tabs = selected.sort((a, b) => a.index - b.index).map(({ index: _, ...row }) => row);
  writeWorkspace(root.slice(8), "files", tabs.length ? { group: layout.group, tabs } : undefined, mode);
}
