import { useState } from "react";
import type { Project } from "../../rpc/gen/rpc";
import { useStartSource } from "../../shell/startSource";
import { Button, Dialog, EmptyState } from "../../ui";
import { closeTargets } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { targetKey } from "../../workbench/target";
import { useProjectData } from "../projects/ProjectData";
import { BlameGutter } from "./BlameGutter";
import { CleanupPanel } from "./CleanupPanel";
import { DependencyLens } from "./deps/DependencyLens";
import { QuickOpen } from "./editor/QuickOpen";
import { GitControls } from "./GitControls";
import { type GitPanel, useGitTools } from "./gitTools";
import { LogView } from "./LogView";
import { MergePanel } from "./merge/MergePanel";
import { openFile } from "./openFile";
import { SourceDiff } from "./SourceDiff";
import s from "./source.module.css";
import { useSource } from "./store";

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
  const panel = useGitTools((state) => state.byProject[projectId]?.panel ?? "log");
  const selected = useGitTools((state) => state.byProject[projectId]?.selected);
  // The last file of this project the user was in.
  const recent = useSource((state) => state.recent.find((key) => key.root === root)?.path);
  const pane = usePane();
  useStartSource("page", pane.active ? { kind: "folder", path: project.path } : undefined);
  const setPanel = (next: GitPanel) => useGitTools.getState().update(projectId, { panel: next });
  // Its own dialog: the one of `Ctrl+P` searches the project of the scope.
  const [quickOpen, setQuickOpen] = useState(false);
  const [mergeOpen, setMergeOpen] = useState(false);
  const blamed = selected?.path ?? recent;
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
            onOpen={(line) => openFile({ root, path: blamed }, { location: { line, column: 1 } })}
          />
        )}
        {panel === "cleanup" && <CleanupPanel target={target} />}
        {panel === "deps" && <DependencyLens projectId={projectId} />}
      </div>
      <Dialog open={mergeOpen} onOpenChange={setMergeOpen} title="충돌 해결" width={1100}>
        {mergeOpen && <MergePanel target={target} />}
      </Dialog>
      {quickOpen && <QuickOpen projectId={projectId} onClose={() => setQuickOpen(false)} />}
    </div>
  );
}
