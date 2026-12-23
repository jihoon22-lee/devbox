import { type Layout, LIMITS, type Pane } from "./layout";
import { targetKey } from "./target";

/** Throws when a rule of a layout is broken. */
export function checkLayout(layout: Layout): void {
  const rule = (holds: boolean, broken: string) => {
    if (!holds) throw new Error(`layout rule broken: ${broken}`);
  };
  const keys = new Set<string>();
  const ids = new Set<number>();
  const walk = (pane: Pane, depth: number, own: string[]) => {
    rule(depth <= LIMITS.depth, "depth over the limit");
    if (pane.kind === "split") {
      rule(pane.ratio >= 0.15 && pane.ratio <= 0.85, `ratio ${pane.ratio}`);
      walk(pane.a, depth + 1, own);
      walk(pane.b, depth + 1, own);
      return;
    }
    const key = targetKey(pane.target);
    rule(!keys.has(key), `target ${key} twice`);
    rule(!ids.has(pane.id), `pane id ${pane.id} twice`);
    keys.add(key);
    ids.add(pane.id);
    own.push(key);
  };
  for (const tab of layout.tabs) {
    const own: string[] = [];
    walk(tab.root, 0, own);
    rule(own.includes(tab.focused), `focused ${tab.focused} is not a pane of its tab`);
  }
  rule(layout.tabs.length <= LIMITS.tabs, "tabs over the limit");
  rule(ids.size <= LIMITS.panes, "panes over the limit");
  rule(layout.tabs.filter((tab) => tab.preview).length <= 1, "more than one preview tab");

  const tabIds = layout.tabs.map((tab) => tab.id);
  rule(new Set(tabIds).size === tabIds.length, "tab id twice");
  rule(
    layout.recent.length === tabIds.length && tabIds.every((id) => layout.recent.includes(id)),
    "recent is not a permutation of the tabs",
  );
  rule(
    tabIds.length ? tabIds.includes(layout.active!) : layout.active === undefined,
    "active does not name a tab exactly when there are tabs",
  );
  const pinned = layout.tabs.filter((tab) => tab.pinned).length;
  rule(
    layout.tabs.slice(0, pinned).every((tab) => tab.pinned),
    "pinned tabs are not in front",
  );
}
