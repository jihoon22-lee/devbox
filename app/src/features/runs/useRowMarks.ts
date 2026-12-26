import { useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { Overview } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { nameQuery } from "../../workbench/labels";
import { activePane } from "../../workbench/layout";
import { interrupted, openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import type { Scope } from "../projects/store";
import { type ActiveRow, ownerKey, rowKey } from "./overview";
import { projectOf } from "./owner";
import { useRunFilters } from "./runFilterStore";
import { useRunReveal } from "./runReveal";

/** What stands for the active pane. A past run marks the row of its definition. */
function useActiveRow(): ActiveRow {
  const { client, state } = useRpcSession();
  const target = useWorkbench((workbench) => activePane(workbench.layout));
  const run = target?.kind === "run" ? target : undefined;
  const read = useQuery({
    ...nameQuery(client, run ?? { kind: "run", id: "" }),
    enabled: !!run && state === "ready",
  });
  if (target?.kind === "container") return { containerId: target.id };
  if (!run) return {};
  return { runId: run.id, projectId: read.data?.projectId, defId: read.data?.title };
}

/**
 * The definition an address named: a filter that hides its row is cleared, the row is marked until the
 * next press, and its latest run opens if the user stayed.
 */
function useRevealed(scope: Scope, data: Overview | undefined, fetching: boolean): [string | undefined, () => void] {
  const reveal = useRunReveal((state) => state.target);
  const { text, state, kind, clear } = useRunFilters();
  const filtered = !!(text || state || kind);
  const [revealed, setRevealed] = useState<string>();
  useEffect(() => {
    // The list of another project does not get the row; the address brings one that does.
    if (!reveal || (scope.kind === "project" && scope.id !== projectOf(reveal.owner))) return;
    // These kinds have no rows of the overview, so there is nothing to wait for.
    if (kind === "container" || kind === "unit") return clear();
    if (!data || fetching) return;
    const row = data.rows.find((row) => ownerKey(row.owner) === ownerKey(reveal.owner) && row.id === reveal.id);
    if (!row && filtered) return clear();
    useRunReveal.setState({ target: undefined });
    setRevealed(row && rowKey(row));
    if (row?.run && reveal.started())
      openTarget({ kind: "run", id: row.run.run.id }, { show: interrupted() ? "behind" : "visible" });
  }, [reveal, scope, data, fetching, filtered, kind, clear]);
  return [revealed, () => setRevealed(undefined)];
}

/** The rows that stand out: the one of the active pane and the one an address pointed at. */
export function useRowMarks(
  scope: Scope,
  data: Overview | undefined,
  fetching: boolean,
): {
  active: ActiveRow;
  /** The `rowKey` of the row an address pointed at. */
  revealed?: string;
  unmark(): void;
} {
  const active = useActiveRow();
  const [revealed, unmark] = useRevealed(scope, data, fetching);
  return { active, revealed, unmark };
}
