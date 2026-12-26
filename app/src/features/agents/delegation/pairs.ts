import type { ChatSupport, PairChoice, PairProblem, Recheck, Rights, SeenPair, TaskRef } from "../../../rpc/gen/rpc";

export interface PairDraft extends PairChoice {
  recheck?: Recheck;
  label?: string;
  note?: string;
  others?: TaskRef[];
  /** The server can require explicit review even when the input itself is unchanged. */
  problem?: PairProblem;
  resolved?: string;
  mustConfirm?: boolean;
}
export const supportsDelegation = (support?: ChatSupport) =>
  support?.state === "ready" && support.support.some(([item, value]) => item === "delegation" && value === "yes");
const levels: Rights[] = ["reads", "edits", "all"];
export function fits(child?: Rights, parent?: Rights) {
  return !!child && !!parent && levels.indexOf(child) <= levels.indexOf(parent);
}
export function stepsFor(support: ChatSupport | undefined, value: string | undefined) {
  if (support?.state !== "ready" || !support.permissions.some((p) => p.value === value)) return;
  return support.steps.find((step) => step.value === value);
}
export function problemOf(
  pair: PairDraft,
  parent: Rights | undefined,
  support: ChatSupport | undefined,
): PairProblem | undefined {
  const step = stepsFor(support, pair.settings.permission);
  if (!step || !parent) return "permission";
  if (!fits(step.child, parent)) return "wider";
  if (pair.place.kind === "project" && !pair.place.baseBranch.trim()) return "project";
}
export function nameFor(tool: string, others: string[]): string {
  let name = tool;
  for (let i = 2; others.includes(name); i++) name = tool + " " + i;
  return name;
}
export function overlaps(folder: string, parent?: string) {
  if (!folder || !parent) return false;
  const end = (path: string) => (path.endsWith("/") ? path : path + "/");
  return end(folder).startsWith(end(parent)) || end(parent).startsWith(end(folder));
}
export function fromSeen({ recheck, cap: _, ...pair }: SeenPair): PairDraft {
  return { ...pair, recheck: recheck ?? undefined, confirm: false };
}
/** Only a choice travels to the daemon, never the words shown or the names of other workers. */
export function choiceFor({ id, name, profile, settings, place, shared, confirm, step }: PairDraft): PairChoice {
  return { id, name, profile, settings, place, shared, confirm, ...(confirm && { step }) };
}
export function sameTarget(a: PairDraft, b: PairDraft): boolean {
  const x = a.place,
    y = b.place;
  return (
    a.profile === b.profile &&
    a.shared === b.shared &&
    a.settings.permission === b.settings.permission &&
    a.settings.model === b.settings.model &&
    a.settings.effort === b.settings.effort &&
    (x.kind === "folder"
      ? y.kind === "folder" && x.path === y.path
      : y.kind === "project" && x.projectId === y.projectId && x.baseBranch === y.baseBranch)
  );
}
