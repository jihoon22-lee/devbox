import type { ReactNode } from "react";
import { AgentDetail } from "./detail/AgentDetail";
import { useAgentsData } from "./hooks";

/** A task in a pane of the body. Keyed, so that nothing of one task reaches another. */
export function AgentPane({ id }: { id: string }): ReactNode {
  const data = useAgentsData({ id });
  return <AgentDetail key={id} id={id} data={data} />;
}
