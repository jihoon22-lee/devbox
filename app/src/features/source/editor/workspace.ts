import type { DocKey } from "../../../rpc/gen/rpc";
import { keyId } from "../../documents/offlineJournal";
import { readWorkspace } from "../../projects/workspace";
import { validCodeKey } from "./location";
import { validPosition } from "./position";
import { emptyTabs, type Tabs } from "./tabs";

const limit = 64;

/** Whether a path may be kept: relative to its project, with nothing a Windows path would need. */
export function relative(key: DocKey) {
  return validCodeKey(key) && !/^[A-Za-z]:|[\\\p{Cc}]/u.test(key.path);
}

/** The code tabs 1.0.5 saved for one project. Nothing writes that record any more. */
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
    layout.tabs.push({ key, id, pinned, group, view: validPosition(row.view) });
    if (row.active === true) layout.active[group] ??= id;
  }
  for (const group of [0, 1] as const) layout.active[group] ??= layout.tabs.find((t) => t.group === group)?.id;
  layout.group = "group" in saved && saved.group === 1 ? 1 : 0;
  if (!layout.active[layout.group]) layout.group = layout.active[0] ? 0 : 1;
  return layout;
}
