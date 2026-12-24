import { useRpcQuery } from "../../rpc/query";
import { Button, EmptyState } from "../../ui";
import { closeTargets } from "../../workbench/open";
import { targetKey } from "../../workbench/target";
import { ProjectError } from "../projects/ProjectError";
import { useCurrentProject } from "../projects/store";
import { LogView } from "./LogView";
import { RunDetailHeader } from "./RunDetailHeader";
import { useLogActions } from "./RunPane";
import s from "./RunsPage.module.css";
import { unavailableText } from "./runPresentation";

export function ContainerPane({ id }: { id: string }) {
  const containers = useRpcQuery("runtime.containers", {}, { refetchInterval: 5000 });
  const container = containers.data?.items.find((row) => row.id === id);
  const current = useCurrentProject((state) => state.id);
  // A container of no project still opens files and pins for the current one.
  const log = useLogActions(container?.projectId ?? current);
  // The log belongs to the container: under the scope it would start anew at each switch.
  const projectId = container?.projectId;
  if (containers.data && !container)
    return (
      <EmptyState
        title={containers.data.available ? "컨테이너를 찾을 수 없습니다" : unavailableText(containers.data.reason)}
        action={<Button onClick={() => void closeTargets([targetKey({ kind: "container", id })])}>닫기</Button>}
      />
    );
  return (
    <div className={s.page}>
      <RunDetailHeader
        projectId={projectId ?? ""}
        container={container}
        externalEditor={log.editor}
        hasCodeEditor
        onPickRun={() => {}}
        onEditorChange={log.setEditor}
      />
      {containers.isError && <ProjectError error={containers.error} retry={() => void containers.refetch()} />}
      {container ? (
        <LogView
          sources={[{ kind: "container", id }]}
          projectId={projectId}
          onPinSources={log.pin}
          onOpenLocation={log.openLocation}
        />
      ) : (
        !containers.isError && <p role="status">컨테이너 불러오는 중…</p>
      )}
    </div>
  );
}
