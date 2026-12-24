import type { PortInfo } from "../../rpc/gen/rpc";

export type PortOwner = { kind: "run" | "container"; id: string; label: string };

/** The run or container a row itself names. A process row is read the same way. */
export function portOwner(
  row: Partial<Pick<PortInfo, "runId" | "containerId" | "publishedBy" | "label">>,
): PortOwner | undefined {
  const container = row.containerId ?? row.publishedBy;
  const [kind, id] = row.runId ? (["run", row.runId] as const) : (["container", container] as const);
  return id ? { kind, id, label: row.label ?? id.slice(0, 8) } : undefined;
}
