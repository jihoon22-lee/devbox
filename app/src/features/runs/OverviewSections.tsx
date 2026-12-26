import type { AgentTask, Overview, OverviewGroup, OverviewRow, PortInfo } from "../../rpc/gen/rpc";
import { DataTable } from "../../ui/DataTable";
import type { Scope } from "../projects/store";
import { DefinitionActions, DefinitionName, type RowHandlers } from "./DefinitionRow";
import { LiveRunActions, LiveRunName } from "./LiveRuns";
import {
  type ActiveRow,
  type OwnerProject,
  ownerKey,
  projectLabel,
  rowKey,
  rowNames,
  runLine,
  scheduleLine,
  shownNext,
} from "./overview";
import { projectOf } from "./owner";
import s from "./RunsPage.module.css";
import { useExpandedRows } from "./runFilterStore";
import { runPlace } from "./runPresentation";

const NO_TASKS: AgentTask[] = [];
const GROUPS: [OverviewGroup, string][] = [
  ["service", "서비스"],
  ["task", "작업"],
  ["schedule", "예약"],
  ["noDefinition", "정의 없는 실행"],
];

function isActive(row: OverviewRow, active: ActiveRow): boolean {
  if (!active.runId) return false;
  if (row.run?.run.id === active.runId || row.others.some((other) => other.run.id === active.runId)) return true;
  return row.definition.state === "known" && projectOf(row.owner) === active.projectId && row.id === active.defId;
}

/** The overview's rows, one list per group. */
export function OverviewSections({
  data,
  scope,
  filtered,
  projects,
  tasks,
  home,
  ports,
  active,
  revealed,
  busy,
  handlers,
}: {
  data: Overview;
  scope: Scope;
  filtered: boolean;
  projects: readonly OwnerProject[];
  tasks: readonly AgentTask[];
  home?: string;
  ports: readonly PortInfo[];
  active: ActiveRow;
  /** The `rowKey` of the row an address pointed at. */
  revealed?: string;
  busy: boolean;
  handlers: RowHandlers;
}) {
  const expanded = useExpandedRows((state) => state.keys);
  const toggle = useExpandedRows((state) => state.toggle);
  const unread = new Map(data.unavailable.map((item) => [ownerKey(item.owner), item.reason.kind]));
  const owner = (row: OverviewRow) => {
    if (row.owner.kind === "personal") return "개인";
    const item = projects.find((item) => item.id === projectOf(row.owner));
    const name = item ? projectLabel(item, projects, home) : projectOf(row.owner);
    return scope.kind === "all" || (item && name !== item.name) ? name : undefined;
  };
  // Only a project that was read can be said to have nothing registered.
  const sayEmpty = scope.kind === "project" && !filtered && !unread.has(`project:${scope.id}`);
  return GROUPS.map(([group, label]) => {
    const rows = data.rows.filter((row) => row.group === group);
    if (!rows.length && (!sayEmpty || group === "noDefinition")) return null;
    const names = rowNames(rows, projects, home);
    const props = (row: OverviewRow) => {
      const key = rowKey(row);
      const { label, repeated } = names.get(key)!;
      const reason = unread.get(ownerKey(row.owner));
      const line = row.schedule
        ? scheduleLine(row, owner(row), reason)
        : runLine(row, { owner: owner(row), ports, repeated, place: runPlace(row.run?.folder, tasks, home) });
      return {
        key,
        shared: { row, label },
        next: shownNext(row, reason),
        line,
        pressed: isActive(row, active),
        revealed: revealed === key,
      };
    };
    return (
      <section key={group} aria-label={label} data-run-group={group}>
        <h3>
          {label} <small>{rows.length}</small>
        </h3>
        {rows.length === 0 ? (
          <p className={s.muted}>등록된 {label} 없음</p>
        ) : (
          <DataTable
            label={`${label} 목록`}
            rows={rows}
            rowKey={rowKey}
            rowProps={(row) => ({ "data-run-row": rowKey(row) })}
            columns={[
              {
                key: "name",
                title: "이름 · 상태",
                render: (row) => {
                  const { key, shared, next, line, pressed, revealed } = props(row);
                  const name = { ...shared, line, pressed, revealed };
                  return row.definition.state === "known" ? (
                    <DefinitionName
                      {...name}
                      next={next}
                      expanded={expanded.has(key)}
                      // Only an open row reads them: a change of a task draws no other row.
                      tasks={expanded.has(key) ? tasks : NO_TASKS}
                      home={home}
                      busy={busy}
                      onToggle={toggle}
                      onStop={handlers.stop}
                    />
                  ) : (
                    <LiveRunName {...name} />
                  );
                },
              },
              {
                key: "actions",
                title: "동작",
                render: (row) => {
                  const Actions = row.definition.state === "known" ? DefinitionActions : LiveRunActions;
                  return <Actions row={row} label={names.get(rowKey(row))!.label} busy={busy} handlers={handlers} />;
                },
              },
            ]}
          />
        )}
      </section>
    );
  });
}
