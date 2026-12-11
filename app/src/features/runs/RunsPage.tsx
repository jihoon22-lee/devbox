import { useNavigate, useRouterState, useSearch } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import type { Definition, LogSource, Suggestion } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { SectionLayout } from "../../shell/SectionLayout";
import { Banner, Button, EmptyState, Menu } from "../../ui";
import { NoProjectState } from "../projects/AddProjectAction";
import { ProjectError } from "../projects/ProjectError";
import { useCurrentProject } from "../projects/store";
import { DefineDialog } from "./DefineDialog";
import { LogView } from "./LogView";
import { ObservationNavigation } from "./ObservationNavigation";
import { type LogEditorTarget, type OpenCodeLocation, useLogLocationOpener } from "./openLogLocation";
import { usePinnedLogSources } from "./pinnedSources";
import { RunDetailHeader } from "./RunDetailHeader";
import { RunList, type RunSelection } from "./RunList";
import { RunSuggestions } from "./RunSuggestions";
import s from "./RunsPage.module.css";
import { SystemOverview } from "./SystemOverview";
import { type RunsSearch, runsSearch } from "./search";
import { useRunActions } from "./useRunActions";
export function RunsPage() {
  const search = runsSearch(useSearch({ strict: false }));
  const navigate = useNavigate();
  const currentProject = useCurrentProject((state) => state.id);
  const navigationKey = useRouterState({
    select: (state) => `${state.location.state.__TSR_key}:${state.location.state.runActivation ?? ""}`,
  });
  const [appliedNavigation, setAppliedNavigation] = useState<string>();
  const projectId = appliedNavigation === navigationKey ? currentProject : (search.projectId ?? currentProject);
  useEffect(() => {
    if (search.projectId) useCurrentProject.getState().set(search.projectId);
    setAppliedNavigation(navigationKey);
  }, [search.projectId, navigationKey]);
  return (
    <div className={s.page}>
      <ObservationNavigation view={search.view} />
      <div className={s.view}>
        {search.view ? (
          <SystemOverview
            key={`${search.view}:${projectId}`}
            view={search.view}
            projectId={projectId}
            onOpenRun={(targetProjectId, runId) =>
              void navigate({ to: "/runs", search: { projectId: targetProjectId, runId } })
            }
          />
        ) : projectId ? (
          <ProjectRuns
            key={`${projectId}:${navigationKey}`}
            projectId={projectId}
            target={search.projectId === projectId ? search : undefined}
            onOpenCode={(key, location) => void navigate({ to: "/source", search: { ...key, ...location } })}
            onOpenAgent={(agentId) => void navigate({ to: "/agents", search: { id: agentId, view: "list" } })}
          />
        ) : (
          <NoProjectState body="실행은 현재 프로젝트의 작업·서비스·예약을 보여 줍니다." />
        )}
      </div>
    </div>
  );
}
function targetSelection(target?: RunsSearch): RunSelection | undefined {
  if (target?.runId) return { definitionId: "", runId: target.runId };
  return target?.task ? { definitionId: target.task } : undefined;
}
export function ProjectRuns({
  projectId,
  target,
  onOpenCode,
  onOpenAgent,
}: {
  projectId: string;
  target?: RunsSearch;
  onOpenCode?: OpenCodeLocation;
  onOpenAgent?: (agentId: string) => void;
}) {
  const client = useRpc();
  const list = useRpcQuery("runtime.list", { projectId, cursor: null });
  const containers = useRpcQuery("runtime.containers", {}, { refetchInterval: 5000 });
  const schedules = useRpcQuery("runtime.schedules", { projectId }, { refetchInterval: 10000 });
  const [selection, setSelection] = useState<RunSelection | undefined>(() => targetSelection(target));
  const targetRunId = target?.runId;
  const targetTask = target?.task;
  useEffect(() => {
    setSelection(targetSelection({ runId: targetRunId, task: targetTask }));
  }, [targetRunId, targetTask]);
  const [editor, setEditor] = useState<{ definition?: Definition; suggestion?: Suggestion }>();
  const [detect, setDetect] = useState(false);
  const [externalEditor, setExternalEditor] = useState<LogEditorTarget>(onOpenCode ? "devbox" : "vscode");
  const openLocation = useLogLocationOpener(client, projectId, externalEditor, onOpenCode);
  const suggestions = useRpcQuery("runtime.detect", { projectId }, { enabled: detect });
  const definition =
    selection && "definitionId" in selection
      ? list.data?.defs.find((row) => row.def.id === selection.definitionId)
      : undefined;
  const runId =
    selection && "definitionId" in selection
      ? (selection.runId ?? list.data?.runs.find((run) => run.defId === selection.definitionId)?.id)
      : undefined;
  const detail = useRpcQuery("runtime.get", { runId: runId ?? "" }, { enabled: !!runId });
  useTopicInvalidation("runtime.changed", [
    ["runtime.list", { projectId, cursor: null }],
    ["runtime.get"],
    ["runtime.schedules", { projectId }],
  ]);
  const actions = useRunActions(projectId, (run) => setSelection({ definitionId: run.defId, runId: run.id }), {
    definitions: list.data?.defs,
    shadowed: list.data?.shadowed,
    onDeleted: (deletedId) =>
      setSelection((cur) => (cur && "definitionId" in cur && cur.definitionId === deletedId ? undefined : cur)),
  });
  useEffect(() => {
    if (!selection && list.data?.defs[0]) setSelection({ definitionId: list.data.defs[0].def.id });
  }, [selection, list.data]);
  const run = detail.data?.run;
  // Known from the selection before a picked run's detail arrives.
  const defId = run?.defId ?? definition?.def.id;
  useEffect(() => {
    if (run && selection && "definitionId" in selection && !selection.definitionId && selection.runId === run.id)
      setSelection({ definitionId: run.defId, runId: run.id });
  }, [run, selection]);
  const container =
    selection && "containerId" in selection
      ? containers.data?.items.find((row) => row.id === selection.containerId)
      : undefined;
  const sources: LogSource[] = runId
    ? [{ kind: "run", runId }]
    : container
      ? [{ kind: "container", id: container.id }]
      : [];
  return (
    <>
      <SectionLayout
        list={
          <div className={s.list}>
            <header className={s.toolbar}>
              <h2>실행</h2>
              <Menu
                trigger={<Button size="sm">작업 추가 ▾</Button>}
                items={[
                  { label: "직접 추가", onSelect: () => setEditor({}), afterClose: true },
                  { label: "자동 감지 제안", onSelect: () => setDetect(true), afterClose: true },
                ]}
              />
            </header>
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
              <Banner tone="info">
                {containers.data.reason === "cliMissing"
                  ? "Docker CLI가 설치되어 있지 않습니다."
                  : "Docker 데몬을 사용할 수 없습니다."}
              </Banner>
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
                selected={selection}
                busy={actions.busy}
                onSelect={setSelection}
                onAction={actions.action}
                onStopOrphan={actions.stopOrphan}
                onEdit={(definition) => setEditor({ definition })}
                onDelete={actions.requestDelete}
                onContainerAction={actions.containerAction}
              />
            )}
          </div>
        }
      >
        <div className={s.page}>
          {actions.feedback}
          <RunDetailHeader
            projectId={projectId}
            definition={definition}
            defId={defId}
            runId={runId}
            run={run}
            container={container}
            externalEditor={externalEditor}
            hasCodeEditor={Boolean(onOpenCode)}
            onPickRun={(pickedDefId, id) => setSelection({ definitionId: pickedDefId, runId: id })}
            onEditorChange={setExternalEditor}
            onOpenAgent={onOpenAgent}
          />
          {detail.isError && <ProjectError error={detail.error} retry={() => void detail.refetch()} />}
          {sources.length ? (
            <LogView
              key={runId ?? container?.id}
              sources={sources}
              projectId={projectId}
              onPinSources={(sources) => usePinnedLogSources.getState().set(projectId, sources)}
              onOpenLocation={openLocation}
            />
          ) : definition && !runId ? (
            <EmptyState
              title={`${definition.def.id} 실행 기록이 없습니다`}
              body="목록에서 시작하면 로그와 종료 결과가 여기에 나타납니다."
            />
          ) : (
            <EmptyState title="실행할 작업을 선택하세요" body="작업을 시작하면 로그와 종료 결과가 여기에 나타납니다." />
          )}
        </div>
      </SectionLayout>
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
    </>
  );
}
