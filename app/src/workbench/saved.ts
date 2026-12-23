import { type Layout, LIMITS, newLeaf, type Pane, prune, type Tab, targetsIn } from "./layout";
import { parseTarget, type Target, targetKey } from "./target";

export const SAVED_KEY = "devbox.workbench";
export const UNREADABLE_KEY = "devbox.workbench.unreadable";

type SavedPane =
  | { kind: "leaf"; target: object }
  | { kind: "split"; dir: string; ratio: number; a: SavedPane; b: SavedPane };

const written = (pane: Pane): SavedPane =>
  pane.kind === "split"
    ? { kind: "split", dir: pane.dir, ratio: pane.ratio, a: written(pane.a), b: written(pane.b) }
    : { kind: "leaf", target: pane.target.kind === "unknown" ? pane.target.raw : pane.target };

/** {"version":1,"active":"<tab id>","tabs":[{"id":"…","pinned":true,"focused":"<targetKey>","root":{…}}]} */
export function encode(layout: Layout, only?: (target: Target) => boolean): string {
  const preview = new Set(layout.tabs.flatMap((tab) => (tab.preview ? targetsIn(tab.root).map(targetKey) : [])));
  const kept = prune(
    layout,
    (target) => target.kind !== "empty" && !preview.has(targetKey(target)) && (only?.(target) ?? true),
  );
  return JSON.stringify({
    version: 1,
    active: kept.active,
    tabs: kept.tabs.map(({ id, pinned, focused, root }) => ({ id, pinned, focused, root: written(root) })),
  });
}

/** The layout of tabs that were read or imported: the active one was used last, then as they stand. */
export function arranged(tabs: Tab[], active: string | undefined): Layout {
  const ids = tabs.map((tab) => tab.id);
  const first = active && ids.includes(active) ? active : ids[0];
  return first ? { tabs, active: first, recent: [first, ...ids.filter((id) => id !== first)] } : { tabs, recent: [] };
}

const record = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);
const ratioOf = (value: unknown) =>
  typeof value === "number" && Number.isFinite(value) ? Math.max(0.15, Math.min(0.85, value)) : 0.5;

function parse(value: Record<string, unknown>, saved: unknown[]): Layout {
  const seen = new Set<string>();
  const ids = new Set<string>();
  // A pane that cannot be used is dropped alone; its neighbour takes the place.
  const walk = (input: unknown, depth: number, own: string[]): Pane | undefined => {
    if (!record(input)) return;
    if (input.kind === "leaf") {
      const target = parseTarget(input.target);
      if (!target || seen.size >= LIMITS.panes) return;
      const key = targetKey(target);
      if (seen.has(key)) return;
      seen.add(key);
      own.push(key);
      return newLeaf(target);
    }
    if (input.kind !== "split") return;
    if (depth >= LIMITS.depth) return walk(input.a, depth, own) ?? walk(input.b, depth, own);
    const a = walk(input.a, depth + 1, own);
    const b = walk(input.b, depth + 1, own);
    if (!a || !b) return a ?? b;
    return { kind: "split", dir: input.dir === "column" ? "column" : "row", ratio: ratioOf(input.ratio), a, b };
  };
  const tabs: Tab[] = [];
  for (const item of saved) {
    if (tabs.length >= LIMITS.tabs) break;
    if (!record(item)) continue;
    const own: string[] = [];
    const root = walk(item.root, 0, own);
    if (!root) continue;
    const id = typeof item.id === "string" && item.id && !ids.has(item.id) ? item.id : crypto.randomUUID();
    ids.add(id);
    const focused = own.find((key) => key === item.focused) ?? own[0]!;
    tabs.push({ id, root, focused, ...(item.pinned === true ? { pinned: true } : {}) });
  }
  tabs.sort((a, b) => Number(!!b.pinned) - Number(!!a.pinned));
  return arranged(tabs, typeof value.active === "string" ? value.active : undefined);
}

/** `undefined` when the value cannot be read as a whole. */
export function decode(raw: string): Layout | undefined {
  try {
    const value: unknown = JSON.parse(raw);
    if (record(value) && value.version === 1 && Array.isArray(value.tabs)) return parse(value, value.tabs);
  } catch {
    // Not JSON, or nested too deeply to walk.
  }
}
