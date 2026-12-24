import type { RunOwner } from "../../rpc/gen/rpc";

/** A record without a project is personal. */
export const ownerOf = (row: { projectId: string | null }): RunOwner =>
  row.projectId === null ? { kind: "personal" } : { kind: "project", id: row.projectId };

export const projectOf = (owner: RunOwner): string | undefined => (owner.kind === "project" ? owner.id : undefined);
