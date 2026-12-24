import { useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { RpcError } from "../../rpc/client";
import type { FileEntry, Project } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { useRpc } from "../../rpc/RpcProvider";
import { Button, useToasts } from "../../ui";
import { startedHere } from "../../workbench/input";
import { openTarget } from "../../workbench/open";
import { needsCloseChoice, useDocuments } from "../documents/store";
import { NoProjectState } from "../projects/AddProjectAction";
import { useProjectData } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { useCreateSession } from "../terminal/useSessions";
import { BranchList } from "./BranchList";
import { ChangesList } from "./ChangesList";
import { CommitBox } from "./CommitBox";
import { closeCodeTab } from "./editor/CodeTabs";
import { openExternalEditor } from "./externalEditor";
import { type FileOperation, FileOperationDialog } from "./FileOperationDialog";
import { type FileAction, FileTree } from "./FileTree";
import { openGitTools, rowPlace, useGitTools } from "./gitTools";
import { SourceNavigation, type SourceSection } from "./SourceNavigation";
import { invalidateProjectTrees } from "./session";
import s from "./source.module.css";

/** What `/source` draws: the list beside the one body. */
export function SourceRoute() {
  const id = useCurrentProject((state) => state.id);
  const projects = useProjectData();
  const project = projects.data?.items.find((p) => p.id === id);
  return project ? (
    <ProjectSource key={project.id} project={project} />
  ) : (
    <NoProjectState body="프로젝트의 파일을 열어 편집할 수 있습니다." />
  );
}

function ProjectSource({ project }: { project: Project }) {
  const root = `project:${project.id}`;
  const target = { projectId: project.id };
  const selected = useGitTools((state) => state.byProject[project.id]?.selected);
  const [section, setSection] = useState<SourceSection>("files");
  const [hidden, setHidden] = useState(false);
  const [operation, setOperation] = useState<FileOperation>();
  const client = useRpc();
  const cache = useQueryClient();
  const createTerminal = useCreateSession();
  const [busy, setBusy] = useState(false);
  const fail = (error: unknown) =>
    useToasts.getState().push({
      tone: "danger",
      title:
        error instanceof RpcError
          ? messageText(error.code, error.detail, error.diagnosticId)
          : error instanceof Error
            ? error.message
            : "파일 작업을 마치지 못했습니다. 경로와 앱 설치를 확인하세요.",
    });
  const action = async (kind: FileAction, entry: FileEntry) => {
    if (busy || useDocuments.getState().windowClosing) return;
    setBusy(true);
    try {
      if (kind === "code" || kind === "cursor" || kind === "zed") {
        await openExternalEditor(client, entry.key, kind);
        return;
      }
      if (kind === "terminal") {
        const here = startedHere();
        const dir = entry.kind === "directory" ? entry.key.path : entry.key.path.split("/").slice(0, -1).join("/");
        const session = await createTerminal({
          projectId: project.id,
          cwd: `${project.path}${dir ? `/${dir}` : ""}`,
          title: dir || project.name,
          command: null,
          attachZellij: null,
        });
        openTarget({ kind: "terminal", id: session.id }, { show: here() ? "focus" : "behind" });
        return;
      }
      if (kind === "delete") {
        const doc = useDocuments.getState().find(entry.key);
        if (doc && needsCloseChoice(doc) && !(await closeCodeTab(entry.key))) return;
      }
      const key =
        kind === "create"
          ? {
              root,
              path:
                entry.kind === "directory"
                  ? `${entry.key.path}/`
                  : entry.key.path.split("/").slice(0, -1).join("/") + "/",
            }
          : entry.key;
      if (key.path === "/") key.path = "";
      setOperation({ kind, key });
    } catch (error) {
      fail(error);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section aria-label="소스 파일">
      <SourceNavigation section={section} onChange={setSection} onOpenTools={() => openGitTools(project.id)}>
        {section === "files" ? (
          <>
            <div className={s.toolbar}>
              <strong>파일</strong>
              <Button
                size="sm"
                disabled={busy}
                onClick={() => setOperation({ kind: "create", key: { root, path: "" } })}
              >
                새 파일
              </Button>
              <Button size="sm" onClick={() => void invalidateProjectTrees(cache, [project.id])}>
                새로고침
              </Button>
            </div>
            <label>
              <input type="checkbox" checked={hidden} onChange={(e) => setHidden(e.currentTarget.checked)} />
              숨김 파일
            </label>
            <FileTree
              projectId={project.id}
              showHidden={hidden}
              onAction={(kind, entry) => void action(kind, entry)}
              onOpen={(twice) => openGitTools(project.id, { panel: "editor" }, rowPlace(twice))}
            />
          </>
        ) : section === "changes" ? (
          <>
            <ChangesList
              target={target}
              selected={selected}
              onSelect={(value, twice) => openGitTools(project.id, { panel: "diff", selected: value }, rowPlace(twice))}
            />
            <CommitBox target={target} />
          </>
        ) : (
          <BranchList target={target} />
        )}
      </SourceNavigation>
      {operation && (
        <FileOperationDialog
          key={JSON.stringify(operation)}
          operation={operation}
          onClose={() => setOperation(undefined)}
        />
      )}
    </section>
  );
}
