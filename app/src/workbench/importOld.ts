import { useCurrentProject } from "../features/projects/store";
import { readWorkspace } from "../features/projects/workspace";
import { startSection } from "../features/settings/preferences";
import type { Tabs } from "../features/source/editor/tabs";
import { readFileTabs } from "../features/source/editor/workspace";
import { lastSection } from "../shell/router";
import { type Layout, LIMITS, newLeaf, type Pane, type Tab } from "./layout";
import { arranged } from "./saved";
import { documentTarget, type Target, targetKey } from "./target";

type OldPane =
  | { kind: "leaf"; session: string }
  | { kind: "split"; dir: "row" | "column"; ratio: number; a: OldPane; b: OldPane };
type OldLayout = { tabs: { id: string; root: OldPane }[]; active?: string };

/** What 1.0.5 kept of the main window. Its keys are only read. */
export interface OldState {
  layouts: Record<string, OldLayout>;
  /** "all" | "none" | "project:<id>" */
  scope: string;
  files?: Tabs;
  run?: string;
  section: string;
}

const clamp = (ratio: number) => (Number.isFinite(ratio) ? Math.max(0.15, Math.min(0.85, ratio)) : 0.5);
const record = (value: unknown): value is Record<string, unknown> =>
  !!value && typeof value === "object" && !Array.isArray(value);
const validId = (value: unknown): value is string => typeof value === "string" && !!value.trim() && value.length <= 256;

// A copy of `sanitizeProjects` of the terminal store, which goes away with that store.
function sanitizeProjects(value: unknown): Record<string, OldLayout> {
  if (!record(value)) return {};
  const output: Record<string, OldLayout> = {};
  for (const [key, saved] of Object.entries(value).slice(0, 200)) {
    if (!validId(key) || !record(saved) || !Array.isArray(saved.tabs)) continue;
    const sessions = new Set<string>(),
      ids = new Set<string>();
    const parse = (input: unknown, seen: Set<string>, depth = 0): OldPane | null => {
      if (depth > 16 || !record(input) || seen.size >= 128) return null;
      if (input.kind === "leaf" && validId(input.session) && !seen.has(input.session)) {
        seen.add(input.session);
        return { kind: "leaf", session: input.session };
      }
      if (input.kind !== "split" || (input.dir !== "row" && input.dir !== "column") || typeof input.ratio !== "number")
        return null;
      const a = parse(input.a, seen, depth + 1),
        b = parse(input.b, seen, depth + 1);
      return a && b ? { kind: "split", dir: input.dir, ratio: clamp(input.ratio), a, b } : null;
    };
    const tabs = saved.tabs.slice(0, 64).flatMap((input) => {
      if (!record(input) || !validId(input.id) || ids.has(input.id)) return [];
      const seen = new Set(sessions),
        root = parse(input.root, seen);
      if (!root) return [];
      seen.forEach((id) => sessions.add(id));
      ids.add(input.id);
      return [{ id: input.id, root }];
    });
    Object.defineProperty(output, key, {
      enumerable: true,
      configurable: true,
      writable: true,
      value: { tabs, active: validId(saved.active) && ids.has(saved.active) ? saved.active : tabs[0]?.id },
    });
  }
  return output;
}

function terminalLayouts() {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem("devbox.terminalLayout") ?? "null");
    return sanitizeProjects(record(saved) && record(saved.state) ? saved.state.byProject : undefined);
  } catch {
    return {};
  }
}

export function readOld(): OldState {
  const { id, unlinked } = useCurrentProject.getState();
  const preference = startSection();
  const state: OldState = {
    layouts: terminalLayouts(),
    scope: id ? `project:${id}` : unlinked ? "none" : "all",
    section: preference === "last" ? lastSection() : preference,
  };
  if (!id) return state;
  const files = readFileTabs(`project:${id}`);
  if (files.tabs.length) state.files = files;
  const run = readWorkspace(id, "run");
  if (record(run) && typeof run.runId === "string" && /^[A-Za-z0-9_-]{1,128}$/.test(run.runId)) state.run = run.runId;
  return state;
}

/** Shells of every scope, then the files and the run of the current project, each target once. */
export function importOld({ layouts, scope, files, run, section }: OldState): Layout {
  const tabs: Tab[] = [];
  const seen = new Set<string>();
  const ids = new Set<string>();
  const leaf = (target: Target): Pane | undefined => {
    const key = targetKey(target);
    if (seen.has(key) || seen.size >= LIMITS.panes) return;
    seen.add(key);
    return newLeaf(target);
  };
  const add = (make: () => Pane | undefined, saved?: string) => {
    if (tabs.length >= LIMITS.tabs) return;
    const root = make();
    if (!root) return;
    const id = saved && !ids.has(saved) ? saved : crypto.randomUUID();
    ids.add(id);
    let first = root;
    while (first.kind === "split") first = first.a;
    tabs.push({ id, root, focused: targetKey(first.target) });
  };
  const shells = (pane: OldPane): Pane | undefined => {
    if (pane.kind === "leaf") return leaf({ kind: "terminal", id: pane.session });
    const a = shells(pane.a);
    const b = shells(pane.b);
    return a && b ? { kind: "split", dir: pane.dir, ratio: pane.ratio, a, b } : (a ?? b);
  };
  /** Shows the pane of `target`, if it was opened, and returns its tab. */
  const focus = (target: Target) => {
    const key = targetKey(target);
    const holds = (pane: Pane): boolean =>
      pane.kind === "leaf" ? targetKey(pane.target) === key : holds(pane.a) || holds(pane.b);
    const tab = tabs.find((tab) => holds(tab.root));
    if (tab) tab.focused = key;
    return tab?.id;
  };

  // Without a project 1.0.5 showed "none"; it stands for "all" until that layout exists.
  const current = layouts[scope] ? scope : scope === "all" ? "none" : scope;
  const projects = Object.keys(layouts).filter((key) => key.startsWith("project:"));
  for (const key of new Set([current, "all", "none", ...projects]))
    for (const tab of layouts[key]?.tabs ?? []) add(() => shells(tab.root), tab.id);

  const fileTarget = (id: string | undefined) => {
    const file = files?.tabs.find((tab) => tab.id === id);
    return file && documentTarget(file.key);
  };
  if (files) {
    const [left, right] = [fileTarget(files.active[0]), fileTarget(files.active[1])];
    const paired: (string | undefined)[] = left && right ? files.active : [];
    if (left && right)
      add(() => {
        const a = leaf(left);
        const b = leaf(right);
        return a && b ? { kind: "split", dir: "row", ratio: 0.5, a, b } : (a ?? b);
      });
    for (const file of files.tabs) if (!paired.includes(file.id)) add(() => leaf(documentTarget(file.key)));
  }
  if (run) add(() => leaf({ kind: "run", id: run }));

  let active: string | undefined;
  if (section === "/source") {
    const target = files && fileTarget(files.active[files.group]);
    active = target && focus(target);
  } else if (section === "/runs") active = run ? focus({ kind: "run", id: run }) : undefined;
  else {
    const shown = layouts[current];
    let pane = shown?.tabs.find((tab) => tab.id === shown.active)?.root;
    while (pane?.kind === "split") pane = pane.a;
    active = pane && focus({ kind: "terminal", id: pane.session });
  }
  return arranged(tabs, active);
}
