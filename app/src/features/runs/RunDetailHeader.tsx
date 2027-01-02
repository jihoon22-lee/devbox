import type { ContainerInfo, Run, RunOwner } from "../../rpc/gen/rpc";
import { Banner } from "../../ui";
import { CheckEvidence } from "./CheckEvidence";
import type { LogEditorTarget } from "./openLogLocation";
import { PastRunPicker } from "./PastRunPicker";
import { RunChips } from "./RunChips";
import { RunFailureTaskAction } from "./RunFailureTaskAction";
import s from "./RunsPage.module.css";
import { failedRun, resultLabel, runStateLabel } from "./runPresentation";
import { ResourceButton } from "./TaskResources";

export function RunDetailHeader({
  owner,
  defId,
  runId,
  run,
  cwd,
  container,
  externalEditor,
  hasCodeEditor,
  onPickRun,
  onEditorChange,
  onOpenAgent,
}: {
  /** Whose run it is, once that is read. */
  owner?: RunOwner;
  defId?: string;
  runId?: string;
  run?: Run;
  /** The folder the run started in, if it is known. */
  cwd?: string;
  container?: ContainerInfo;
  externalEditor: LogEditorTarget;
  hasCodeEditor: boolean;
  onPickRun: (defId: string, runId: string) => void;
  onEditorChange: (editor: LogEditorTarget) => void;
  onOpenAgent?: (agentId: string) => void;
}) {
  return (
    <header className={s.detailHeader}>
      <h2>{defId ?? container?.name ?? "실행 로그"}</h2>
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
      {defId && runId && owner && (
        <PastRunPicker owner={owner} defId={defId} value={runId} shown={run} onPick={(id) => onPickRun(defId, id)} />
      )}
      {run && (
        <>
          {failedRun(run) && (
            <RunFailureTaskAction key={`fix-${run.id}`} run={run} cwd={cwd} onOpenAgent={onOpenAgent} />
          )}
          {!run.windows && (
            <ResourceButton key={`stats-${run.id}`} target={{ kind: "run", id: run.id }} label={run.defId} />
          )}
          <RunChips key={run.id} run={run} />
          <CheckEvidence key={`proof-${run.id}`} run={run} cwd={cwd} />
          {run.windows && (
            <Banner tone="info">
              {run.windows.notice}
              <br />
              실행 폴더: {run.windows.directory}
            </Banner>
          )}
        </>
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
