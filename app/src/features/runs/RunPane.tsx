import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import type { LogSource } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { useStartSource } from "../../shell/startSource";
import { Button, EmptyState, useToasts } from "../../ui";
import { useKept } from "../../workbench/kept";
import { findPane, retarget } from "../../workbench/layout";
import { changeOrWarn, closeTargets, openTarget } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { useProjectList } from "../projects/ProjectData";
import { ProjectError } from "../projects/ProjectError";
import { useCurrentProject } from "../projects/store";
import { LogView } from "./LogView";
import { type LogEditorTarget, useLogLocationOpener } from "./openLogLocation";
import { usePinnedLogSources } from "./pinnedSources";
import { RunDetailHeader } from "./RunDetailHeader";
import s from "./RunsPage.module.css";

/** What a pane of a run and of a container share: where file locations open, and pinning to the bottom panel. */
export function useLogActions(projectId: string | undefined) {
  const client = useRpc();
  const navigate = useNavigate();
  const [editor, setEditor] = useKept<LogEditorTarget>("editor", "devbox");
  const openLocation = useLogLocationOpener(client, projectId ?? "", editor, (key, location) => {
    void navigate({ to: "/source", search: { ...key, ...location } });
  });
  const projects = useProjectList();
  const pin = (sources: LogSource[]) => {
    if (!projectId) return;
    usePinnedLogSources.getState().set(projectId, sources);
    // The bottom panel shows the current project's: say where these went when it shows another.
    if (useCurrentProject.getState().id === projectId) return;
    const name = projects.data?.items.find((project) => project.id === projectId)?.name ?? projectId;
    useToasts.getState().push({ tone: "info", title: `${name}의 하단 로그에 고정했습니다` });
  };
  return {
    editor,
    setEditor,
    openLocation: projectId ? openLocation : undefined,
    pin: projectId ? pin : undefined,
    openAgent: (agentId: string) => void navigate({ to: "/agents", search: { id: agentId, view: "list" } }),
  };
}

export function RunPane({ id }: { id: string }) {
  const { key: paneKey, active } = usePane();
  const detail = useRpcQuery("runtime.get", { runId: id });
  const missing = detail.error?.code === "runtime.run_not_found";
  const run = !missing && detail.data?.run.id === id ? detail.data.run : undefined;
  // A retarget keeps the pane's head while the other run of the same definition loads.
  const [origin, setOrigin] = useState<{ projectId: string; defId: string }>();
  if (run && (origin?.projectId !== run.projectId || origin.defId !== run.defId))
    setOrigin({ projectId: run.projectId, defId: run.defId });
  const projectId = origin?.projectId;
  const list = useRpcQuery("runtime.list", { projectId: projectId ?? "", cursor: null }, { enabled: !!projectId });
  const definition = list.data?.defs.find((row) => row.def.id === origin?.defId);
  useTopicInvalidation("runtime.changed", [
    ["runtime.get", { runId: id }],
    ["runtime.list", { projectId: projectId ?? "", cursor: null }],
  ]);
  const log = useLogActions(projectId);
  const [shown, setShown] = useState<LogSource[]>([]);
  // Only this run's log alone has a single folder; the ID keeps the last run's report from counting.
  const [only, ...others] = shown;
  const single = !others.length && only?.kind === "run" && only.runId === id;
  const cwd = active && run && single && detail.data?.cwd;
  useStartSource("page", cwd ? { kind: "folder", path: cwd } : undefined);

  const pickRun = (_defId: string, runId: string) => {
    const target = { kind: "run", id: runId } as const;
    if (findPane(useWorkbench.getState().layout, targetKey(target))) openTarget(target);
    else if (paneKey) changeOrWarn((layout) => retarget(layout, paneKey, target));
  };

  if (missing)
    return (
      <EmptyState
        title="실행 기록을 찾을 수 없습니다"
        body="기록이 지워졌거나 다른 데몬의 실행입니다."
        action={<Button onClick={() => void closeTargets([targetKey({ kind: "run", id })])}>닫기</Button>}
      />
    );
  return (
    <div className={s.page}>
      <RunDetailHeader
        projectId={projectId ?? ""}
        definition={definition}
        defId={origin?.defId}
        runId={id}
        run={run}
        externalEditor={log.editor}
        hasCodeEditor
        onPickRun={pickRun}
        onEditorChange={log.setEditor}
        onOpenAgent={log.openAgent}
      />
      {detail.isError && <ProjectError error={detail.error} retry={() => void detail.refetch()} />}
      {run ? (
        <LogView
          key={run.id}
          sources={[{ kind: "run", runId: run.id }]}
          projectId={run.projectId}
          onSourcesChange={setShown}
          onPinSources={log.pin}
          onOpenLocation={log.openLocation}
        />
      ) : (
        !detail.isError && <p role="status">실행 기록 불러오는 중…</p>
      )}
    </div>
  );
}
