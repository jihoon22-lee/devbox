import { Banner, Button, EmptyState } from "../../ui";
import { closeTargets } from "../../workbench/open";
import { targetKey } from "../../workbench/target";
import { useContainers } from "./ContainerSection";
import { dockerText } from "./dockerText";
import { LogView } from "./LogView";
import { RunDetailHeader } from "./RunDetailHeader";
import { useLogActions } from "./RunPane";
import s from "./RunsPage.module.css";
import { clockText } from "./runPresentation";

export function ContainerPane({ id }: { id: string }) {
  const { data, state, readMs, retry } = useContainers(true);
  const container = data?.items.find((row) => row.id === id);
  const failed = state && state !== "read" ? dockerText[state] : undefined;
  const again = (state === "tooSlow" || state === "unreadable") && <Button onClick={retry}>다시 시도</Button>;
  // The log belongs to the container: under the scope it would start anew at each switch.
  const projectId = container?.projectId;
  // A container of no project pins to `personal`, but only once that is known.
  const log = useLogActions(projectId ? `project:${projectId}` : data?.projectsUnavailable ? null : "personal");
  if (state && !container)
    return (
      <EmptyState
        title={failed?.title ?? "컨테이너를 찾을 수 없습니다"}
        body={failed?.action}
        action={
          <>
            {again}
            <Button onClick={() => void closeTargets([targetKey({ kind: "container", id })])}>닫기</Button>
          </>
        }
      />
    );
  return (
    <div className={s.page}>
      <RunDetailHeader
        container={container}
        externalEditor={log.editor}
        hasCodeEditor
        onPickRun={() => {}}
        onEditorChange={log.setEditor}
      />
      {failed && readMs !== undefined && (
        <Banner tone="info" actions={again}>
          {failed.title} {failed.action} {clockText(readMs)}에 읽은 목록입니다.
        </Banner>
      )}
      {container ? (
        <LogView
          sources={[{ kind: "container", id }]}
          owner={projectId ? { kind: "project", id: projectId } : undefined}
          onPinSources={log.pin}
          onOpenLocation={log.openLocation}
        />
      ) : (
        <p role="status">컨테이너 불러오는 중…</p>
      )}
    </div>
  );
}
