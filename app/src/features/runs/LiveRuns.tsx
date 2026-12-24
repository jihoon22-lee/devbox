import { memo } from "react";
import type { OverviewRow } from "../../rpc/gen/rpc";
import { Button, StatusDot } from "../../ui";
import { rowOpener } from "../../workbench/menus";
import { bringIntoView, type RowHandlers } from "./DefinitionRow";
import s from "./RunsPage.module.css";
import { liveRun, runStateLabel, runTone } from "./runPresentation";

/** A run without a definition it can be started from: only its log and stop remain. */
export const LiveRunName = memo(function LiveRunName({
  row,
  label,
  line,
  pressed,
  revealed,
}: {
  row: OverviewRow;
  label: string;
  line: string;
  pressed: boolean;
  revealed: boolean;
}) {
  const run = row.run!.run;
  return (
    <div className={s.rowSummary}>
      <Button
        variant="ghost"
        size="sm"
        title={row.id}
        aria-label={`${label} 로그`}
        aria-pressed={pressed}
        {...(revealed ? { ref: bringIntoView, "aria-current": "true" as const } : {})}
        {...rowOpener({ kind: "run", id: run.id })}
      >
        <StatusDot tone={runTone(run)} label={runStateLabel[run.state]} />
        <span className={s.runName}>{row.id}</span>
      </Button>
      <span>{line}</span>
    </div>
  );
});

export const LiveRunActions = memo(function LiveRunActions({
  row,
  label,
  busy,
  handlers,
}: {
  row: OverviewRow;
  label: string;
  busy: boolean;
  handlers: RowHandlers;
}) {
  const run = row.run!.run;
  return (
    <div className={s.actions}>
      <Button
        size="sm"
        disabled={busy || !liveRun(run)}
        // Undo restarts from the definition, so this stop has none.
        onClick={() => handlers.stop(run, false)}
        aria-label={`${label} 중지`}
      >
        중지
      </Button>
    </div>
  );
});
