import { useState } from "react";
import type { LogSource, RunOwner } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { useStartSource } from "../../shell/startSource";
import { usePageVisible } from "../../shell/visibility";
import { Button, EmptyState, useToasts } from "../../ui";
import { useKept } from "../../workbench/kept";
import { findPane, retarget } from "../../workbench/layout";
import { changeOrWarn, closeTargets, openTarget } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { useProjectList } from "../projects/ProjectData";
import { ProjectError } from "../projects/ProjectError";
import { scopeOf, useCurrentProject } from "../projects/store";
import { openFile } from "../source/openFile";
import { LogView } from "./LogView";
import { type LogEditorTarget, useLogLocationOpener } from "./openLogLocation";
import { ownerKey } from "./overview";
import { ownerOf } from "./owner";
import { type PinOwner, scopeOwner, usePinnedLogSources } from "./pinnedSources";
import { RunDetailHeader } from "./RunDetailHeader";
import s from "./RunsPage.module.css";

/**
 * What a pane of a run and of a container share: where file locations open, and pinning to the bottom
 * panel. `owner` is whose list a pin goes to; `null` while that could not be read. `shared` is what the
 * `personal` list is called: everything and unlinked work show it too.
 */
export function useLogActions(owner: PinOwner | null | undefined, shared = "전체·미연결", cwd?: string | null) {
  const client = useRpc();
  const [choice, setEditor] = useKept<LogEditorTarget>("editor", "devbox");
  const projects = useProjectList();
  const hasCodeEditor =
    cwd === undefined ||
    owner !== "personal" ||
    !projects.data ||
    projects.data.items.some(({ path }) => !cwd || path === cwd || cwd.startsWith(`${path.replace(/\/$/, "")}/`));
  const editor = !hasCodeEditor && choice === "devbox" ? "vscode" : choice;
  const openLocation = useLogLocationOpener(client, editor, (key, { line, column = 1 }) => {
    openFile(key, { location: { line, column } });
  });
  const pin = (sources: LogSource[]) => {
    const toast = (title: string) => useToasts.getState().push({ tone: "info", title });
    if (!owner) return toast("이 컨테이너가 어느 프로젝트의 것인지 아직 알 수 없습니다.");
    usePinnedLogSources.getState().set(owner, sources);
    // The bottom panel shows the list of its scope: say where these went when that is another one.
    if (scopeOwner(scopeOf(useCurrentProject.getState())) === owner) return;
    if (owner === "personal") return toast(`${shared}의 하단 로그에 고정했습니다`);
    const id = owner.slice("project:".length);
    toast(`${projects.data?.items.find((project) => project.id === id)?.name ?? id}의 하단 로그에 고정했습니다`);
  };
  return {
    editor,
    hasCodeEditor,
    setEditor,
    openLocation,
    pin: owner === undefined ? undefined : pin,
    openAgent: (agentId: string) => void openTarget({ kind: "agent", id: agentId }, { place: "preview" }),
  };
}

export function RunPane({ id }: { id: string }) {
  const { key: paneKey, active } = usePane();
  const visible = usePageVisible();
  const detail = useRpcQuery("runtime.get", { runId: id }, { enabled: visible });
  const missing = detail.error?.code === "runtime.run_not_found";
  const run = !missing && detail.data?.run.id === id ? detail.data.run : undefined;
  // A retarget keeps the pane's head while the other run of the same definition loads.
  const [origin, setOrigin] = useState<{ owner: RunOwner; defId: string }>();
  const owner = run && ownerOf(run);
  if (run && owner && (!origin || ownerKey(origin.owner) !== ownerKey(owner) || origin.defId !== run.defId))
    setOrigin({ owner, defId: run.defId });
  useTopicInvalidation("runtime.changed", [["runtime.get", { runId: id }]]);
  const log = useLogActions(origin && ownerKey(origin.owner), "개인", detail.data?.cwd ?? null);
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
        owner={origin?.owner}
        defId={origin?.defId}
        runId={id}
        run={run}
        cwd={run && detail.data?.cwd}
        externalEditor={log.editor}
        hasCodeEditor={log.hasCodeEditor}
        onPickRun={pickRun}
        onEditorChange={log.setEditor}
        onOpenAgent={log.openAgent}
      />
      {detail.isError && <ProjectError error={detail.error} retry={() => void detail.refetch()} />}
      {run ? (
        <LogView
          key={run.id}
          sources={[{ kind: "run", runId: run.id }]}
          owner={owner}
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
