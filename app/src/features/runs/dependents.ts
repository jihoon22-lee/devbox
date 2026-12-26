import type { Definition, DefinitionList, RunDef } from "../../rpc/gen/rpc";

const needs = (def: RunDef): readonly string[] => (def.kind === "schedule" ? [def.task] : def.dependsOn);

/** The definitions that name `id` themselves. */
export const dependentsOf = (defs: readonly Definition[], id: string): Definition[] =>
  defs.filter(({ def }) => needs(def).includes(id));

/**
 * What needs `id` so that the daemon refuses to delete it. One of this PC that the deleted one hides takes
 * its place, where its kind allows that.
 */
export function keptBy({ defs, shadowed }: Pick<DefinitionList, "defs" | "shadowed">, id: string): Definition[] {
  const next = shadowed.find(({ def }) => def.id === id)?.def.kind;
  return dependentsOf(defs, id).filter(({ def }) =>
    def.kind === "schedule" ? next !== "task" : next === undefined || next === "schedule",
  );
}

/** The schedules that start `id`: as their task, or as a step before it. */
export function schedulesReaching(defs: readonly Definition[], id: string): string[] {
  const reached = new Set([id]);
  // What is added on the way is visited too.
  for (const step of reached) for (const { def } of dependentsOf(defs, step)) reached.add(def.id);
  return defs
    .filter(({ def }) => def.kind === "schedule" && def.id !== id && reached.has(def.id))
    .map(({ def }) => def.id);
}
