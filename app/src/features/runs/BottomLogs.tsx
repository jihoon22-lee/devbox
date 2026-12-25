import { useState } from "react";
import type { LogSource } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { usePageVisible } from "../../shell/visibility";
import { Button, EmptyState, ErrorState } from "../../ui";
import { type Scope, scopeOf, useCurrentProject } from "../projects/store";
import { LogView } from "./LogView";
import s from "./LogView.module.css";
import { type LogEditorTarget, type OpenCodeLocation, useLogLocationOpener } from "./openLogLocation";
import { scopeOwner, usePinnedLogSources } from "./pinnedSources";

export function BottomLogs({ onOpenCode }: { onOpenCode?: OpenCodeLocation } = {}) {
  const id = useCurrentProject((state) => state.id);
  const unlinked = useCurrentProject((state) => state.unlinked);
  const scope = scopeOf({ id, unlinked });
  return <ScopedBottomLogs key={id ?? scope.kind} scope={scope} onOpenCode={onOpenCode} />;
}
function ScopedBottomLogs({ scope, onOpenCode }: { scope: Scope; onOpenCode?: OpenCodeLocation }) {
  const client = useRpc();
  const [editor, setEditor] = useState<LogEditorTarget>(onOpenCode ? "devbox" : "vscode");
  const openLocation = useLogLocationOpener(client, editor, onOpenCode);
  const owner = scopeOwner(scope);
  const projectId = scope.kind === "project" ? scope.id : undefined;
  const pinned = usePinnedLogSources((state) => state.byOwner[owner]);
  // Unlinked work has no latest run to fall back on: it shows its pins only.
  const fallback = !pinned?.length && scope.kind !== "unlinked";
  const params = { projectId: projectId ?? null, limit: 1 };
  const visible = usePageVisible();
  const recent = useRpcQuery("runtime.runs", params, { enabled: fallback && visible });
  // On return, wait for the latest ID before reopening a potentially obsolete stream.
  const [resting, setResting] = useState(!visible);
  if (!visible && !resting) setResting(true);
  if (visible && resting && !recent.isFetching) setResting(false);
  useTopicInvalidation("runtime.changed", [["runtime.runs", params]]);
  const latest = recent.data?.items[0];
  const sources: LogSource[] = pinned?.length ? pinned : fallback && latest ? [{ kind: "run", runId: latest.id }] : [];
  if (fallback && recent.isError)
    return (
      <ErrorState
        title="최근 실행을 불러오지 못했습니다"
        action={<Button onClick={() => void recent.refetch()}>다시 시도</Button>}
      />
    );
  if (fallback && recent.isPending) return <EmptyState title="최근 실행을 불러오는 중입니다" />;
  return (
    <div className={s.bottom}>
      <LogView
        fill
        paused={fallback && resting}
        extraTools={
          <div className={s.toolbar}>
            {pinned?.length ? (
              <Button size="sm" onClick={() => usePinnedLogSources.getState().clear(owner)}>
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
        }
        sources={sources}
        projectId={projectId}
        onPinSources={(sources) => usePinnedLogSources.getState().set(owner, sources)}
        onOpenLocation={openLocation}
      />
    </div>
  );
}
