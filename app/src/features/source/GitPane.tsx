import { useEffect, useState } from "react";
import type { Project } from "../../rpc/gen/rpc";
import { folderSource, useStartSource } from "../../shell/startSource";
import { Button, Dialog, EmptyState } from "../../ui";
import { closeTargets } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { targetKey } from "../../workbench/target";
import { keyId } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { useProjectData } from "../projects/ProjectData";
import { BlameGutter } from "./BlameGutter";
import { CleanupPanel } from "./CleanupPanel";
import { DependencyLens } from "./deps/DependencyLens";
import { CodeTabs } from "./editor/CodeTabs";
import { QuickOpen } from "./editor/QuickOpen";
import { GitControls } from "./GitControls";
import { choosePanel, type GitPanel, useGitTools } from "./gitTools";
import { LogView } from "./LogView";
import { MergePanel } from "./merge/MergePanel";
import { SourceDiff } from "./SourceDiff";
import s from "./source.module.css";
import { projectTabs, useSource } from "./store";

/** The Git tools of one project. The scope does not reach it. */
export function GitPane({ projectId }: { projectId: string }) {
  const projects = useProjectData();
  const project = projects.data?.items.find((p) => p.id === projectId);
  if (project) return <ProjectTools key={project.id} project={project} />;
  // Only a list that has answered can say a project is gone.
  return projects.data ? (
    <EmptyState
      title="프로젝트를 찾을 수 없습니다"
      action={<Button onClick={() => void closeTargets([targetKey({ kind: "source", projectId })])}>닫기</Button>}
    />
  ) : null;
}

function ProjectTools({ project }: { project: Project }) {
  const projectId = project.id;
  const root = `project:${projectId}`;
  const target = { projectId };
  useEffect(() => useSource.getState().resume(root), [root]);
  const panel = useGitTools((state) => state.byProject[projectId]?.panel ?? "editor");
  const selected = useGitTools((state) => state.byProject[projectId]?.selected);
  const active = useSource((state) => {
    const layout = projectTabs(state, root);
    return layout.tabs.find((tab) => tab.id === layout.active[layout.group]);
  });
  const pane = usePane();
  useStartSource("page", pane.active ? folderSource(project.path, active?.key.path) : undefined);
  const locationRequest = useSource((state) => (active ? state.locations[keyId(active.key)]?.request : undefined));
  useEffect(() => {
    if (locationRequest !== undefined) useGitTools.getState().update(projectId, { panel: "editor" });
  }, [locationRequest, projectId]);
  // Quick open can select the active tab again. Wait for its document without requesting a cursor move.
  const request = useSource((s) => (s.reveal?.root === root ? s.reveal : undefined));
  const reveal = useDocuments((s) => {
    if (!request?.path) return;
    if (panel === "editor" || s.windowClosing || active?.key.path !== request.path) return false;
    const doc = s.find(active.key);
    if (!doc || (doc.state === "Loading" && !doc.error)) return;
    return doc.state !== "Loading";
  });
  useEffect(() => {
    if (reveal === undefined || useSource.getState().reveal !== request) return;
    useSource.setState({ reveal: undefined });
    if (reveal) useGitTools.getState().update(projectId, { panel: "editor" });
  }, [request, reveal, projectId]);
  const setPanel = (next: GitPanel) => choosePanel(projectId, { panel: next });
  // Its own dialog: the one of `Ctrl+P` searches the project of the scope.
  const [quickOpen, setQuickOpen] = useState(false);
  const [mergeOpen, setMergeOpen] = useState(false);
  const blamed = selected?.path ?? active?.key.path;
  return (
    <div className={s.workspace}>
      <div className={s.toolbar}>
        <Button size="sm" onClick={() => setQuickOpen(true)}>
          빠른 열기 · Ctrl+P
        </Button>
        <Button size="sm" onClick={() => setMergeOpen(true)}>
          충돌 해결
        </Button>
      </div>
      <GitControls target={target} />
      <div className={s.toolbar}>
        <Button aria-pressed={panel === "editor"} onClick={() => setPanel("editor")}>
          편집기
        </Button>
        {selected && (
          <Button aria-pressed={panel === "diff"} onClick={() => setPanel("diff")}>
            선택한 변경 · {selected.path}
          </Button>
        )}
        <Button aria-pressed={panel === "log"} onClick={() => setPanel("log")}>
          커밋 기록
        </Button>
        <Button aria-pressed={panel === "blame"} disabled={!blamed} onClick={() => setPanel("blame")}>
          줄별 변경 기록
        </Button>
        <Button aria-pressed={panel === "cleanup"} onClick={() => setPanel("cleanup")}>
          작업 폴더 정리
        </Button>
        <Button aria-pressed={panel === "deps"} onClick={() => setPanel("deps")}>
          의존성 점검
        </Button>
      </div>
      <div className={s.editorWorkspace} hidden={panel !== "editor"}>
        <CodeTabs root={root} />
      </div>
      {panel !== "editor" && (
        <div className={s.gitPanel}>
          {panel === "diff" &&
            selected &&
            (selected.conflicted ? (
              <MergePanel target={target} initialPath={selected.path} choice={selected} />
            ) : (
              <SourceDiff target={target} path={selected.path} staged={selected.staged} />
            ))}
          {panel === "log" && <LogView target={target} />}
          {panel === "blame" && blamed && (
            <BlameGutter
              target={target}
              path={blamed}
              onOpen={(line) => {
                void useSource.getState().open({ root, path: blamed }, { pinned: true, location: { line, column: 1 } });
                setPanel("editor");
              }}
            />
          )}
          {panel === "cleanup" && <CleanupPanel target={target} />}
          {panel === "deps" && <DependencyLens projectId={projectId} />}
        </div>
      )}
      <Dialog open={mergeOpen} onOpenChange={setMergeOpen} title="충돌 해결" width={1100}>
        {mergeOpen && <MergePanel target={target} />}
      </Dialog>
      {quickOpen && <QuickOpen projectId={projectId} onClose={() => setQuickOpen(false)} />}
    </div>
  );
}
