import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import type { AgentTask, Overview, Run, Suggestion } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { isListCollapsed, useLayout } from "../../shell/layout";
import { Banner, Button, EmptyState, Menu } from "../../ui";
import { startedHere } from "../../workbench/input";
import { nameQuery } from "../../workbench/labels";
import { activePane, findPane, retarget } from "../../workbench/layout";
import { changeOrWarn, interrupted, openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { useAgentSummary } from "../agents/AgentData";
import { AddProjectAction, useNoRegisteredProjects } from "../projects/AddProjectAction";
import { useOptionalProjectData, useProjectList } from "../projects/ProjectData";
import { type Scope, scopeOf, useCurrentProject } from "../projects/store";
import { ChooseOwner } from "./ChooseOwner";
import { ContainerSection, containerView, useContainers } from "./ContainerSection";
import { DefineDialog } from "./DefineDialog";
import type { RowHandlers } from "./DefinitionRow";
import { OverviewSections } from "./OverviewSections";
import { type ActiveRow, ownerKey, projectLabel, rowKey } from "./overview";
import { projectOf } from "./owner";
import { RunFilters } from "./RunFilters";
import { RunSuggestions } from "./RunSuggestions";
import s from "./RunsPage.module.css";
import { useRunFilters } from "./runFilterStore";
import { clockText } from "./runPresentation";
import { useRunReveal } from "./runReveal";
import { usePortList } from "./systemMetrics";
import { openSystem } from "./systemView";
import { UnitSection, unitView, useUnits } from "./UnitSection";
import { UnreadOwners } from "./UnreadOwners";
import { useOverview } from "./useOverview";
import { useRunActions } from "./useRunActions";

const NO_TASKS: AgentTask[] = [];

function ListHead({ onAdd, onDetect }: { onAdd: () => void; onDetect?: () => void }): ReactNode {
  return (
    <header className={s.toolbar}>
      <h2>실행</h2>
      <Menu
        trigger={<Button size="sm">작업 추가 ▾</Button>}
        items={[
          { label: "직접 추가", onSelect: onAdd, afterClose: true },
          ...(onDetect ? [{ label: "자동 감지 제안", onSelect: onDetect, afterClose: true }] : []),
        ]}
      />
      <Button size="sm" onClick={() => openSystem()}>
        시스템 상태
      </Button>
    </header>
  );
}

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

/** Where a new run is shown: in the pane of the one it follows, or else in a tab of its own. */
function showRun(run: Run, previousId: string | undefined, stayed: boolean): void {
  const target = { kind: "run", id: run.id } as const;
  const earlier = previousId && targetKey({ kind: "run", id: previousId });
  if (earlier && findPane(useWorkbench.getState().layout, earlier))
    changeOrWarn((layout) => retarget(layout, earlier, target));
  // Behind in another section too: an answer that comes late does not take the user there.
  else if (stayed) openTarget(target, { place: "preview", show: "visible" });
  else openTarget(target, { show: "behind" });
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

/** What `/runs` draws: the list beside the one body. A scope changes the list alone. */
export function RunsRoute() {
  const id = useCurrentProject((state) => state.id);
  const unlinked = useCurrentProject((state) => state.unlinked);
  const scope = useMemo(() => scopeOf({ id, unlinked }), [id, unlinked]);
  const projectId = scope.kind === "project" ? scope.id : undefined;
  const filter = useRunFilters();
  const filtered = !!(filter.text || filter.state || filter.kind);
  const overview = useOverview(scope, filter);
  const collapsed = useLayout(isListCollapsed);
  // Another type's filter reads neither of them.
  const showContainers = !filter.kind || filter.kind === "container";
  const showUnits = !filter.kind || filter.kind === "unit";
  const containers = useContainers(!collapsed && showContainers);
  const units = useUnits(!collapsed && showUnits);

  const shared = useOptionalProjectData();
  // Outside the shell's provider the same list is read directly.
  const own = useProjectList(!shared);
  const projects = (shared ?? own).data?.items ?? [];
  const noProjects = useNoRegisteredProjects() && scope.kind === "all";
  const tasks = useAgentSummary()?.list.data?.items ?? NO_TASKS;
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const ports = usePortList(!collapsed).data?.items ?? [];

  const [adding, setAdding] = useState<{ projectId: string; suggestion?: Suggestion }>();
  const [choosing, setChoosing] = useState(false);
  // The project whose suggestions are open; they leave with its scope.
  const [detect, setDetect] = useState<string>();
  if (detect && detect !== projectId) setDetect(undefined);
  const suggestions = useRpcQuery("runtime.detect", { projectId: detect ?? "" }, { enabled: !!detect });

  const active = useActiveRow();
  const [revealed, unmark] = useRevealed(scope, overview.data, overview.fetching);
  // Whether the user is still where the last start or restart was pressed.
  const stayed = useRef<() => boolean>(() => false);
  const ownerLabel = (id: string) => {
    const item = projects.find((p) => p.id === id);
    return item ? projectLabel(item, projects, home, true) : id;
  };
  const actions = useRunActions((run, previousId) => showRun(run, previousId, stayed.current()), ownerLabel);

  // One object for the life of the list, so that a row is drawn again only when it changes.
  const latest = useRef({ actions, rows: overview.data?.rows });
  latest.current = { actions, rows: overview.data?.rows };
  const handlers = useMemo<RowHandlers>(
    () => ({
      start: (row) => {
        stayed.current = startedHere();
        // A schedule starts its task, whose row has the runs.
        const task = row.schedule?.task;
        const previous = task
          ? (latest.current.rows?.find((other) => ownerKey(other.owner) === ownerKey(row.owner) && other.id === task)
              ?.run?.run.id ?? row.schedule?.last?.runId)
          : row.run?.run.id;
        latest.current.actions.start(row.owner, task ?? row.id, previous);
      },
      stop: (run, undoable) => latest.current.actions.stop(run, undoable),
      restart: (run) => {
        stayed.current = startedHere();
        latest.current.actions.restart(run);
      },
      edit: (row) => latest.current.actions.edit(row.owner, row.id),
      remove: (row) => latest.current.actions.remove(row.owner, row.id, row.run?.run),
    }),
    [],
  );

  const list = useRef<HTMLDivElement>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: A new scope's list starts at its top.
  useEffect(() => {
    if (list.current) list.current.scrollTop = 0;
  }, [scope]);

  const containerRows = containerView(containers.data, scope, filter.text, filter.state);
  const unitRows = unitView(units.data, scope, filter.text, filter.state);
  // Of each kind on show: whether its read ended, whether it missed something, and how many rows it has.
  const kinds = [
    filter.kind !== "container" &&
      filter.kind !== "unit" && {
        ended: !!overview.data && !overview.error,
        missed: !!overview.data?.unavailable.length,
        count: overview.data?.rows.length ?? 0,
      },
    showContainers && {
      ended: !!containers.state,
      // Without Docker there is no container to miss.
      missed: (containers.state !== "read" && containers.state !== "notInstalled") || containerRows.unknown,
      count: containerRows.primary.length + containerRows.others.length,
    },
    showUnits && {
      ended: !!(units.data || units.error || units.unavailable),
      missed: !!(units.error || units.unavailable || units.data?.truncated) || unitRows.unknown,
      count: unitRows.rows.length,
    },
  ].filter((kind) => !!kind);
  const none = kinds.every((kind) => kind.ended && !kind.count);
  const noMatch = filtered && none;
  // Said only of what was read: Docker that is missing has its own line.
  const nothingUnlinked =
    scope.kind === "unlinked" && !filtered && none && containers.state === "read" && !kinds.some((kind) => kind.missed);

  return (
    <div className={s.list} ref={list} onClickCapture={unmark}>
      <ListHead
        onAdd={() => (projectId ? setAdding({ projectId }) : setChoosing(true))}
        onDetect={projectId ? () => setDetect(projectId) : undefined}
      />
      <RunFilters clearable={!noMatch} />
      {actions.feedback}
      {overview.error &&
        (overview.data ? (
          <Banner
            tone="warn"
            actions={
              <Button size="sm" onClick={overview.retry}>
                다시 시도
              </Button>
            }
          >
            실행 목록을 다시 읽지 못했습니다. {clockText(overview.data.readMs)}에 읽은 내용입니다.
          </Banner>
        ) : (
          <Banner
            tone="danger"
            actions={
              <Button size="sm" onClick={overview.retry}>
                다시 불러오기
              </Button>
            }
          >
            실행 목록을 불러오지 못했습니다. 저장된 정의는 유지됩니다.
          </Banner>
        ))}
      <UnreadOwners unread={overview.unread} projects={projects} onRetry={overview.retry} />
      {detect && (
        <RunSuggestions
          items={suggestions.data}
          isPending={suggestions.isPending}
          error={suggestions.isError ? suggestions.error : null}
          onRetry={() => void suggestions.refetch()}
          onPick={(suggestion) => setAdding({ projectId: detect, suggestion })}
          onClose={() => setDetect(undefined)}
        />
      )}
      {overview.pending && <p role="status">실행 목록을 불러오는 중…</p>}
      {noProjects && (
        <EmptyState
          title="등록된 프로젝트가 없습니다"
          body="프로젝트를 추가하면 서비스와 작업이 여기에 보입니다."
          action={<AddProjectAction />}
        />
      )}
      {noMatch && (
        <div className={s.muted}>
          <p>
            {kinds.some((kind) => kind.missed)
              ? "읽은 곳에는 조건에 맞는 항목이 없습니다."
              : "조건에 맞는 항목이 없습니다."}
          </p>
          <Button size="sm" onClick={filter.clear}>
            필터 지우기
          </Button>
        </div>
      )}
      {nothingUnlinked && <p className={s.muted}>미연결 항목이 없습니다.</p>}
      <div className={s.listGroups}>
        {overview.data && (
          <OverviewSections
            data={overview.data}
            scope={scope}
            // Rows of the filter before can still be up while this one is read.
            filtered={filtered || overview.narrowed}
            projects={projects}
            tasks={tasks}
            home={home}
            ports={ports}
            active={active}
            revealed={revealed}
            busy={actions.busy}
            handlers={handlers}
          />
        )}
        {showContainers && (
          <ContainerSection
            read={containers}
            view={containerRows}
            scope={scope}
            filtered={!!(filter.text || filter.state)}
            projects={projects}
            activeId={active.containerId}
            busy={actions.busy}
            onAction={actions.containerAction}
          />
        )}
        {showUnits && <UnitSection read={units} view={unitRows} projects={projects} />}
      </div>
      {choosing && (
        <ChooseOwner
          home={home}
          onPick={(owner) => {
            setChoosing(false);
            const projectId = projectOf(owner);
            if (projectId !== undefined) setAdding({ projectId });
          }}
          onClose={() => setChoosing(false)}
        />
      )}
      {adding && (
        <DefineDialog
          key={adding.suggestion?.id ?? "new"}
          projectId={adding.projectId}
          projectLabel={ownerLabel(adding.projectId)}
          suggestion={adding.suggestion}
          onClose={() => setAdding(undefined)}
          onSaved={() => {
            overview.retry();
            if (detect) void suggestions.refetch();
          }}
        />
      )}
    </div>
  );
}
