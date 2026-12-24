import type { RunOwner } from "../../rpc/gen/rpc";

/** A record without a project is personal. */
export const ownerOf = (row: { projectId: string | null }): RunOwner =>
  row.projectId === null ? { kind: "personal" } : { kind: "project", id: row.projectId };

export const projectOf = (owner: RunOwner): string | undefined => (owner.kind === "project" ? owner.id : undefined);

/** Whose runs `runtime.runs` reads; without an owner everybody's. Only a personal owner is named as such. */
export const runsOf = (owner?: RunOwner): { owner?: RunOwner; projectId: string | null } =>
  owner?.kind === "personal" ? { owner, projectId: null } : { projectId: owner?.id ?? null };
