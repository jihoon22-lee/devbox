import { useRenameReport } from "../features/notes/renameReportStore";
import { type Scope, useCurrentProject } from "../features/projects/store";
import { revealRun } from "../features/runs/runReveal";
import { linkOwner, runLink } from "../features/runs/search";
import { SETTINGS_TABS, type SettingsTab, useSettingsUi } from "../features/settings/open";
import { sourceLink } from "../features/source/sourceLink";
import { toolsSearch } from "../features/tools/search";
import { useToolsView } from "../features/tools/toolsView";
import { useLayout } from "../shell/layout";
import { currentSection, goSection, showSection } from "./history";
import { findPane } from "./layout";
import { admits, interrupted, openFromOutside, openTarget } from "./open";
import { useWorkbench } from "./store";
import { parseTarget, type Target, targetKey } from "./target";

export interface Link {
  /** The list on the left. Without it the list stays (settings, search). */
  section?: string;
  /**
   * Only on an address that names an owner and no target. `personal` asks for a list that has the personal
   * rows: the one on screen stays, unless it is a project's.
   */
  scope?: Scope | { kind: "personal" };
  target?: Target;
  /** A look at the target: the next one may replace its tab. */
  place?: "preview";
  /** Puts a view, a tab or a line number into the screen's store before it opens. */
  prepare?: (behind: boolean) => void;
}

export const AGENT_ID = /^[A-Za-z0-9_-]{1,128}$/;

/**
 * Reads the address of a section or of a pane, which is also what a notice points at. The values come from
 * outside (a notification, a deep link, another window), so each is checked before use.
 */
export function readLink(pathname: string, search: Record<string, unknown>): Link | undefined {
  if (pathname === "/search") return { target: { kind: "page", name: "search" } };
  if (pathname === "/settings") return settingsLink(search);
  if (pathname === "/notes") return noteLink(search);
  if (pathname === "/tools") return toolsLink(search);
  if (pathname === "/runs") return runsLink(search);
  if (pathname === "/source") return sourceLink(search);
  if (pathname === "/agents") return agentLink(search);
}

function settingsLink({ tab }: Record<string, unknown>): Link {
  return {
    target: { kind: "page", name: "settings" },
    ...(SETTINGS_TABS.includes(tab as SettingsTab) && {
      prepare: () => useSettingsUi.getState().setTab(tab as SettingsTab),
    }),
  };
}

function agentLink({ id, view }: Record<string, unknown>): Link | undefined {
  // These are targets of their own; a task named beside one is not opened.
  if (view === "grid" || view === "history")
    return { section: "/agents", target: { kind: "page", name: `agents-${view}` } };
  if (typeof id !== "string" || !AGENT_ID.test(id)) return;
  return { section: "/agents", target: { kind: "agent", id }, place: "preview" };
}

function noteLink({ path, rename }: Record<string, unknown>): Link | undefined {
  const target = parseTarget({ kind: "document", root: "vault", path });
  const opId = typeof rename === "string" && /^[0-9a-f]{1,64}$/.test(rename) ? rename : undefined;
  if (!target && !opId) return;
  return {
    section: "/notes",
    ...(target && { target, place: "preview" as const }),
    ...(opId && { prepare: () => useRenameReport.getState().show(opId) }),
  };
}

/** A bare address chooses the list only. */
function toolsLink(search: Record<string, unknown>): Link | undefined {
  const view = toolsSearch(search);
  if (!Object.keys(view).length) return;
  return {
    section: "/tools",
    target: { kind: "page", name: "tools" },
    prepare: (behind) => useToolsView.getState()[behind ? "later" : "show"](view),
  };
}

const named = (value: unknown): value is string => typeof value === "string" && !!value.trim() && value.length <= 256;

/** Takes what `run-links.json` has: a notice's address, and in this window an owner alone or a run alone too. */
function runsLink(search: Record<string, unknown>): Link | undefined {
  const { runId, task } = search;
  // A run is found by its ID alone.
  const target = parseTarget({ kind: "run", id: runId });
  const unowned = search.projectId === undefined && search.owner === undefined;
  if (unowned ? !target : !runLink(search)) return;
  if (target) return { section: "/runs", target };
  // Without a run the address names an owner, and perhaps a definition in its list.
  const owner = linkOwner(search);
  if (runId !== undefined || !owner || (owner.kind === "project" && !named(owner.id))) return;
  if (task === undefined) return { section: "/runs", scope: owner };
  return named(task) ? { section: "/runs", scope: owner, prepare: () => revealRun(owner, task) } : undefined;
}

function showScope(scope: NonNullable<Link["scope"]>): void {
  const project = useCurrentProject.getState();
  if (scope.kind === "personal") {
    if (project.id !== undefined) project.showUnlinked();
  } else if (scope.kind === "unlinked") project.showUnlinked();
  else project.set(scope.kind === "project" ? scope.id : undefined);
}

/** In the tab the user looks at. */
function isInFront(target: Target): boolean {
  const { layout } = useWorkbench.getState();
  return findPane(layout, targetKey(target))?.tab.id === layout.active;
}

/** `outside`: nobody pressed anything here, so a dialog, a menu or a composition is not disturbed. */
export function applyLink(link: Link, { outside = false }: { outside?: boolean } = {}): boolean {
  const behind = outside && interrupted();
  // A task asked for from outside keeps its tab: it must not take the place of one the user is looking through.
  const place = outside && link.target?.kind === "agent" ? undefined : link.place;
  if (link.target) {
    // Behind a dialog or a composition the pane on screen is left as it is.
    if (behind && isInFront(link.target)) return false;
    // Before anything changes: a link that is refused changes nothing.
    if (!admits(link.target, { place, seen: !behind })) return false;
  }
  link.prepare?.(behind);
  if (!behind) {
    // Before the list: a project's saved panels come in with it and may fold the list.
    if (link.scope) showScope(link.scope);
    // With a target the list is not asked for, so a folded one stays folded.
    // A section that is shown already is not gone to again: its address may still hold what is being opened.
    if (link.section && link.section !== currentSection()) (link.target ? showSection : goSection)(link.section);
    else if (link.section && !link.target) useLayout.getState().showList();
  }
  if (!link.target) return !behind;
  if (outside) return openFromOutside(link.target, place);
  return place ? openTarget(link.target, { place }) : openTarget(link.target);
}
