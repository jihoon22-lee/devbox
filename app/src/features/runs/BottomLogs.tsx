import { useState } from "react";
import type { LogSource } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { Button, EmptyState, ErrorState } from "../../ui";
import { NoProjectState } from "../projects/AddProjectAction";
import { useCurrentProject } from "../projects/store";
import { LogView } from "./LogView";
import { type LogEditorTarget, type OpenCodeLocation, useLogLocationOpener } from "./openLogLocation";
import { usePinnedLogSources } from "./pinnedSources";

export function BottomLogs({ onOpenCode }: { onOpenCode?: OpenCodeLocation } = {}) {
  const projectId = useCurrentProject((state) => state.id);
  return projectId ? (
    <ProjectBottomLogs key={projectId} projectId={projectId} onOpenCode={onOpenCode} />
  ) : (
    <NoProjectState />
  );
}
function ProjectBottomLogs({ projectId, onOpenCode }: { projectId: string; onOpenCode?: OpenCodeLocation }) {
  const client = useRpc();
  const [editor, setEditor] = useState<LogEditorTarget>(onOpenCode ? "devbox" : "vscode");
  const openLocation = useLogLocationOpener(client, projectId, editor, onOpenCode);
  const pinned = usePinnedLogSources((state) =>
    Object.hasOwn(state.byProject, projectId) ? state.byProject[projectId] : undefined,
  );
  const recent = useRpcQuery("runtime.runs", { projectId, limit: 1 }, { enabled: !pinned?.length });
  useTopicInvalidation("runtime.changed", [["runtime.runs", { projectId, limit: 1 }]]);
  const latest = recent.data?.items[0];
  const sources: LogSource[] = pinned?.length ? pinned : latest ? [{ kind: "run", runId: latest.id }] : [];
  if (!pinned?.length && recent.isError)
    return (
      <ErrorState
        title="최근 실행을 불러오지 못했습니다"
        action={<Button onClick={() => void recent.refetch()}>다시 시도</Button>}
      />
    );
  if (!pinned?.length && recent.isPending) return <EmptyState title="최근 실행을 불러오는 중입니다" />;
  return (
    <div style={{ height: "100%", display: "flex", flexDirection: "column", minHeight: 0, overflow: "auto" }}>
      <div
        style={{
          display: "flex",
          alignItems: "center",
          gap: "var(--space-2)",
          padding: "var(--space-1) var(--space-2)",
        }}
      >
        {pinned?.length ? (
          <Button size="sm" onClick={() => usePinnedLogSources.getState().clear(projectId)}>
            고정 해제
          </Button>
        ) : null}
        <label style={{ marginInlineStart: "auto", fontSize: "var(--text-xs)", color: "var(--fg-muted)" }}>
          파일 위치 열기{" "}
          <select value={editor} onChange={(event) => setEditor(event.target.value as LogEditorTarget)}>
            {onOpenCode && <option value="devbox">Devbox 코드 편집기</option>}
            <option value="vscode">VS Code</option>
            <option value="cursor">Cursor</option>
          </select>
        </label>
      </div>
      <LogView
        sources={sources}
        projectId={projectId}
        onPinSources={(sources) => usePinnedLogSources.getState().set(projectId, sources)}
        onOpenLocation={openLocation}
      />
    </div>
  );
}
