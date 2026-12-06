import type { ContainerInfo, Definition, Run } from "../../rpc/gen/rpc";
import { Banner } from "../../ui";
import type { LogEditorTarget } from "./openLogLocation";
import { PastRunPicker } from "./PastRunPicker";
import { RunChips } from "./RunChips";
import { RunFailureTaskAction } from "./RunFailureTaskAction";
import s from "./RunsPage.module.css";
import { failedRun, resultLabel, runStateLabel } from "./runPresentation";

export function RunDetailHeader({
  projectId,
  definition,
  defId,
  runId,
  run,
  container,
  externalEditor,
  hasCodeEditor,
  onPickRun,
  onEditorChange,
  onOpenAgent,
}: {
  projectId: string;
  definition?: Definition;
  defId?: string;
  runId?: string;
  run?: Run;
  container?: ContainerInfo;
  externalEditor: LogEditorTarget;
  hasCodeEditor: boolean;
  onPickRun: (defId: string, runId: string) => void;
  onEditorChange: (editor: LogEditorTarget) => void;
  onOpenAgent?: (agentId: string) => void;
}) {
  return (
    <header className={s.detailHeader}>
      <h2>{definition?.def.id ?? run?.defId ?? container?.name ?? "실행 로그"}</h2>
      {run && (
        <div className={s.metadata}>
          <span>상태 {runStateLabel[run.state]}</span>
          <span>
            실행 ID <code>{run.id}</code>
          </span>
          <span>PID {run.pid ?? "—"}</span>
          <span>재시작 {run.restarts}회</span>
          <span>{resultLabel(run)}</span>
        </div>
      )}
      {/* Outside the run's blocks: it stays mounted while a picked run loads, so the select keeps focus. */}
      {defId && runId && (
        <PastRunPicker
          projectId={projectId}
          defId={defId}
          value={runId}
          shown={run}
          onPick={(id) => onPickRun(defId, id)}
        />
      )}
      {run && (
        <>
          {failedRun(run) && <RunFailureTaskAction key={`fix-${run.id}`} run={run} onOpenAgent={onOpenAgent} />}
          <RunChips key={run.id} run={run} />
          {run.windows && (
            <Banner tone="info">
              {run.windows.notice}
              <br />
              실행 폴더: {run.windows.directory}
            </Banner>
          )}
        </>
      )}
      {definition?.def.kind === "schedule" && (
        <p>
          예약 {definition.def.cron} · {definition.def.tz ?? "현지 시간"} · 작업 {definition.def.task}
        </p>
      )}
      <label className={s.editorChoice}>
        파일 위치 열기{" "}
        <select value={externalEditor} onChange={(event) => onEditorChange(event.target.value as LogEditorTarget)}>
          {hasCodeEditor && <option value="devbox">Devbox 코드 편집기</option>}
          <option value="vscode">VS Code</option>
          <option value="cursor">Cursor</option>
        </select>
      </label>
    </header>
  );
}
