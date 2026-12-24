import { useEffect } from "react";
import type { DocKey } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { folderSource, useStartSource } from "../../shell/startSource";
import { Button, EmptyState } from "../../ui";
import { askedFor } from "../../workbench/documents";
import { useKept } from "../../workbench/kept";
import { closeTargets } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { documentTarget, targetKey } from "../../workbench/target";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { useProjectList } from "../projects/ProjectData";
import { CodeEditor } from "./editor/CodeEditor";
import { rememberPosition } from "./positions";
import { useSource } from "./store";

/** One project file. A pane restored from a saved layout looks at the disk before it claims the file. */
export function FilePane({ docKey }: { docKey: DocKey }) {
  const { root, path } = docKey;
  const id = keyId(docKey);
  const { active } = usePane();
  const project = useProjectList().data?.items.find((item) => `project:${item.id}` === root);
  useStartSource("page", active ? folderSource(project?.path, path) : undefined);
  const location = useSource((state) => state.locations[id]);
  const check = useSource((state) => state.checks[id]);
  // Decided once for the pane: nobody asked for this file in this run, so it came from the saved layout.
  const [restored] = useKept(
    "restored",
    () => !useDocuments.getState().find(docKey) && (askedFor(docKey) === 0 || check !== undefined),
  );
  useEffect(() => {
    if (restored && useSource.getState().checks[id] === undefined)
      useSource.setState(({ checks }) => ({ checks: { ...checks, [id]: 0 } }));
  }, [restored, id]);
  useEffect(() => rememberPosition({ root, path }), [root, path]);
  return restored ? (
    <RestoredFile key={check ?? 0} docKey={{ root, path }} location={location} />
  ) : (
    <CodeEditor docKey={{ root, path }} location={location} />
  );
}

function RestoredFile({
  docKey,
  location,
}: {
  docKey: DocKey;
  location?: Parameters<typeof CodeEditor>[0]["location"];
}) {
  const open = useDocuments((state) => !!state.find(docKey));
  const closing = useDocuments((state) => state.windowClosing);
  const file = useRpcQuery("files.stat", { key: docKey }, { enabled: !open && !closing, staleTime: 0 });
  const checking = closing || file.isFetching || !file.isFetchedAfterMount;
  if (!open && checking) return <EmptyState title="저장된 파일을 확인하는 중…" />;
  if (!open && (file.isError || !file.data || file.data.kind !== "file" || keyId(file.data.key) !== keyId(docKey)))
    return (
      <EmptyState
        title="저장된 파일을 다시 열 수 없습니다"
        body="파일이 이동되거나 삭제되었는지 확인하세요."
        action={
          <>
            <Button onClick={() => void file.refetch()}>다시 확인</Button>
            <Button onClick={() => void closeTargets([targetKey(documentTarget(docKey))])}>닫기</Button>
          </>
        }
      />
    );
  return <CodeEditor docKey={docKey} location={location} restored />;
}
