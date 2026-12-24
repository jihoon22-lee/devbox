import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef, useState } from "react";
import type { Definition, Run, Suggestion } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Banner, Button, Menu } from "../../ui";
import { currentSection } from "../../workbench/history";
import { startedHere } from "../../workbench/input";
import { nameQuery } from "../../workbench/labels";
import { activePane, findPane, retarget } from "../../workbench/layout";
import { MOVED } from "../../workbench/moved";
import { changeOrWarn, interrupted, openTarget } from "../../workbench/open";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { NoProjectState } from "../projects/AddProjectAction";
import { useCurrentProject } from "../projects/store";
import { DefineDialog } from "./DefineDialog";
import { type ActiveRow, RunList } from "./RunList";
import { RunSuggestions } from "./RunSuggestions";
import s from "./RunsPage.module.css";
import { unavailableText } from "./runPresentation";
import { useRunReveal } from "./runReveal";
import { openSystem } from "./systemView";
import { useRunActions } from "./useRunActions";

/** What `/runs` draws: the list beside the one body. */
export function RunsRoute() {
  const projectId = useCurrentProject((state) => state.id);
  return projectId ? (
    <ProjectRunList key={projectId} projectId={projectId} />
  ) : (
    <div className={s.list}>
      <ListHead />
      <NoProjectState body="실행은 현재 프로젝트의 작업·서비스·예약을 보여 줍니다." />
    </div>
  );
}

function ListHead({ onAdd, onDetect }: { onAdd?: () => void; onDetect?: () => void }): ReactNode {
  return (
    <header className={s.toolbar}>
      <h2>실행</h2>
      <Menu
        trigger={
          <Button size="sm" disabled={!onAdd}>
            작업 추가 ▾
          </Button>
        }
        items={[
          { label: "직접 추가", onSelect: () => onAdd?.(), afterClose: true },
          { label: "자동 감지 제안", onSelect: () => onDetect?.(), afterClose: true },
        ]}
      />
      <Button size="sm" onClick={() => openSystem()}>
        시스템 상태
      </Button>
    </header>
  );
}

/** The row that stands for the active pane. A past run marks the row of its definition. */
function useActiveRow(projectId: string): ActiveRow {
  const { client, state } = useRpcSession();
  const target = useWorkbench((workbench) => activePane(workbench.layout));
  const run = target?.kind === "run" ? target : undefined;
  const read = useQuery({
    ...nameQuery(client, run ?? { kind: "run", id: "" }),
    enabled: !!run && state === "ready",
  });
  if (target?.kind === "container") return { containerId: target.id };
  if (!run) return {};
  return { runId: run.id, defId: read.data?.projectId === projectId ? read.data.title : undefined };
}

/** Where a new run is shown: in the pane of the one it follows, or else in a tab of its own. */
function showRun(run: Run, previousId: string | undefined, stayed: boolean): void {
  const target = { kind: "run", id: run.id } as const;
  const earlier = previousId && targetKey({ kind: "run", id: previousId });
  if (earlier && findPane(useWorkbench.getState().layout, earlier))
    changeOrWarn((layout) => retarget(layout, earlier, target));
  // Behind in another section too: an answer that comes late does not take the user there.
  else if (stayed && MOVED.has(currentSection() ?? "/runs")) openTarget(target, { place: "preview", show: "visible" });
  else openTarget(target, { show: "behind" });
}

/**
 * The definition an address named: its row is marked until the next press, and its latest run opens if
 * the user stayed.
 */
function useRevealed(projectId: string, runs: Run[] | undefined): [string | undefined, () => void] {
  const reveal = useRunReveal((state) => state.target);
  const [revealed, setRevealed] = useState<string>();
  useEffect(() => {
    if (!reveal || reveal.projectId !== projectId || !runs) return;
    useRunReveal.setState({ target: undefined });
    setRevealed(reveal.task);
    const latest = runs.find((run) => run.defId === reveal.task);
    if (latest && reveal.started())
      openTarget({ kind: "run", id: latest.id }, { show: interrupted() ? "behind" : "visible" });
  }, [reveal, projectId, runs]);
  return [revealed, () => setRevealed(undefined)];
}

function ProjectRunList({ projectId }: { projectId: string }) {
  const list = useRpcQuery("runtime.list", { projectId, cursor: null });
  const containers = useRpcQuery("runtime.containers", {}, { refetchInterval: 5000 });
  const schedules = useRpcQuery("runtime.schedules", { projectId }, { refetchInterval: 10000 });
  const [editor, setEditor] = useState<{ definition?: Definition; suggestion?: Suggestion }>();
  const [detect, setDetect] = useState(false);
  const suggestions = useRpcQuery("runtime.detect", { projectId }, { enabled: detect });
  useTopicInvalidation("runtime.changed", [
    ["runtime.list", { projectId, cursor: null }],
    ["runtime.schedules", { projectId }],
  ]);
  const active = useActiveRow(projectId);
  // A list read anew for this visit: a cached one may not have the run the address was about.
  const [revealed, unmark] = useRevealed(projectId, list.isFetching ? undefined : list.data?.runs);
  // Whether the user is still where the last start or restart was pressed.
  const stayed = useRef<() => boolean>(() => false);
  const actions = useRunActions(projectId, (run, previousId) => showRun(run, previousId, stayed.current()), {
    definitions: list.data?.defs,
    shadowed: list.data?.shadowed,
    runs: list.data?.runs,
  });
  return (
    <div className={s.list} onClickCapture={unmark}>
      <ListHead onAdd={() => setEditor({})} onDetect={() => setDetect(true)} />
      {actions.feedback}
      {list.isError && (
        <Banner
          tone="danger"
          actions={
            <Button size="sm" onClick={() => void list.refetch()}>
              다시 불러오기
            </Button>
          }
        >
          실행 목록을 불러오지 못했습니다. 저장된 정의는 유지됩니다.
        </Banner>
      )}
      {containers.isError && (
        <Banner
          tone="warn"
          actions={
            <Button size="sm" onClick={() => void containers.refetch()}>
              다시 불러오기
            </Button>
          }
        >
          컨테이너 목록을 불러오지 못했습니다.
        </Banner>
      )}
      {containers.data && !containers.data.available && (
        <Banner tone="info">{unavailableText(containers.data.reason)}</Banner>
      )}
      {schedules.isError && (
        <Banner
          tone="warn"
          actions={
            <Button size="sm" onClick={() => void schedules.refetch()}>
              예약 다시 불러오기
            </Button>
          }
        >
          예약 상태를 불러오지 못했습니다.
        </Banner>
      )}
      {detect && (
        <RunSuggestions
          items={suggestions.data}
          isPending={suggestions.isPending}
          error={suggestions.isError ? suggestions.error : null}
          onRetry={() => void suggestions.refetch()}
          onPick={(suggestion) => setEditor({ suggestion })}
          onClose={() => setDetect(false)}
        />
      )}
      {!list.data && !list.isError ? (
        <p role="status">실행 불러오는 중…</p>
      ) : (
        <RunList
          projectId={projectId}
          definitions={list.data?.defs ?? []}
          runs={list.data?.runs ?? []}
          containers={containers.data}
          schedules={schedules.data?.items ?? []}
          trust={list.data?.trust ?? "not_required"}
          active={active}
          revealed={revealed}
          busy={actions.busy}
          onAction={(kind, definition, run) => {
            if (kind !== "stop") stayed.current = startedHere();
            actions.action(kind, definition, run);
          }}
          onStopOrphan={actions.stopOrphan}
          onEdit={(definition) => setEditor({ definition })}
          onDelete={actions.requestDelete}
          onContainerAction={actions.containerAction}
        />
      )}
      {editor && (
        <DefineDialog
          key={editor.definition?.def.id ?? editor.suggestion?.id ?? "new"}
          projectId={projectId}
          {...editor}
          onClose={() => setEditor(undefined)}
          onSaved={() => {
            if (detect) void suggestions.refetch();
          }}
        />
      )}
    </div>
  );
}
