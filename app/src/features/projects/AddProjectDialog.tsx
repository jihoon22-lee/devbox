import { useQueryClient } from "@tanstack/react-query";
import { useId, useRef, useState } from "react";
import type { Methods, Project } from "../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Button, Dialog, Tabs, useToasts } from "../../ui";
import { CloneProjectForm } from "./CloneProjectForm";
import { repositoryName } from "./clone-url";
import { isRegisteredProject, PROJECT_KEYS, useOptionalProjectData, useProjectList } from "./ProjectData";
import { ProjectError } from "./ProjectError";
import s from "./Projects.module.css";
import { useCurrentProject } from "./store";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onAdded?: (projectId: string) => void;
}
export function AddProjectDialog(props: Props) {
  // Each opening starts with an empty path and no stale mutation error.
  return props.open ? <AddProjectContent onOpenChange={props.onOpenChange} onAdded={props.onAdded} /> : null;
}
function AddProjectContent({ onOpenChange, onAdded }: Pick<Props, "onOpenChange" | "onAdded">) {
  const shared = useOptionalProjectData();
  useProjectList(!shared);
  const scan = useRpcQuery("projects.scan", {});
  const add = useRpcMutation("projects.add");
  const clone = useRpcMutation("projects.clone");
  const [tab, setTab] = useState("folder");
  const pending = add.isPending || clone.isPending;
  const qc = useQueryClient();
  const locked = useRef(false);
  const formId = useId();
  const [path, setPath] = useState("");
  const [url, setUrl] = useState("");
  const [dirOverride, setDirOverride] = useState<string>();
  const cloneName = repositoryName(url.trim());
  const dir = dirOverride ?? (cloneName ? `~/projects/${cloneName}` : "");
  const [addedPaths, setAddedPaths] = useState<string[]>([]);
  // The daemon resolves aliases and symlinks before returning a registered path.
  const recentPaths = useRef(new Set<string>());
  const notifyAdded = (project: Project) => {
    const containsProject = (path: string) =>
      path !== project.path && project.path.startsWith(path === "/" ? "/" : `${path}/`);
    // A scan or clone may outlive the list that was visible at submit.
    const registered = qc.getQueryData<Methods["projects.list"]["result"]>(PROJECT_KEYS[0])?.items;
    if (
      registered?.some(({ path, id }) => containsProject(path) && isRegisteredProject(qc, id)) ||
      [...recentPaths.current].some(containsProject)
    ) {
      useToasts.getState().push({
        tone: "info",
        title: "하위 프로젝트를 추가했습니다",
        body: `이 폴더에서 실행 중인 프로세스가 이제 ‘${project.name}’ 프로젝트에 표시될 수 있습니다.`,
      });
    }
    recentPaths.current.add(project.path);
    if (project.gitWarnings?.length) {
      useToasts.getState().push({
        tone: "warn",
        title: "외부 명령을 실행할 수 있는 Git 설정이 있습니다",
        body: `설정: ${project.gitWarnings.map((warning) => warning.key).join(", ")}. Git 작업 시 설정된 훅과 필터가 실행될 수 있습니다.`,
      });
    }
    useCurrentProject.getState().set(project.id);
    onAdded?.(project.id);
    // Successful registration never becomes a retryable mutation due to refresh failure.
    void qc.invalidateQueries({ queryKey: ["projects.list"] });
    void qc.invalidateQueries({ queryKey: ["projects.scan"] });
  };
  const settled = () => {
    locked.current = false;
  };
  const submit = (value: string, keepOpen = false) => {
    const trimmed = value.trim();
    if (locked.current || !trimmed) return;
    locked.current = true;
    add.mutate(
      { path: trimmed },
      {
        onSuccess: (project) => {
          notifyAdded(project);
          if (keepOpen && !onAdded) {
            setAddedPaths((previous) => (previous.includes(trimmed) ? previous : [...previous, trimmed]));
          } else {
            onOpenChange(false);
          }
        },
        onSettled: settled,
      },
    );
  };
  const submitClone = (url: string, dir: string) => {
    if (locked.current) return;
    locked.current = true;
    clone.mutate(
      { url, dir },
      {
        onSuccess: (project) => {
          notifyAdded(project);
          onOpenChange(false);
        },
        onSettled: settled,
      },
    );
  };
  const candidates =
    scan.data?.candidates.filter((candidate) => !candidate.registered || addedPaths.includes(candidate.path)) ?? [];
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!locked.current) onOpenChange(open);
      }}
      title="프로젝트 추가"
      description="WSL 안의 폴더를 고르거나 경로를 입력하세요."
      width={620}
      footer={
        <>
          <Button disabled={pending} onClick={() => onOpenChange(false)}>
            닫기
          </Button>
          <Button
            type="submit"
            form={formId}
            variant="primary"
            disabled={pending || (tab === "clone" ? !cloneName || !dir.trim() : !path.trim())}
          >
            {tab === "clone" ? (pending ? "가져오는 중…" : "가져오기") : pending ? "추가 중…" : "추가"}
          </Button>
        </>
      }
    >
      <Tabs
        label="프로젝트 추가 방법"
        active={tab}
        items={[
          { id: "folder", label: "폴더에서" },
          { id: "clone", label: "Git 주소로" },
        ]}
        onSelect={(id) => {
          if (!locked.current) {
            add.reset();
            clone.reset();
            if (tab === "clone" && id !== tab) {
              setUrl("");
              setDirOverride(undefined);
            }
            setTab(id);
          }
        }}
      />
      {tab === "clone" ? (
        <>
          {clone.error && <ProjectError error={clone.error} />}
          {clone.isPending && <p role="status">저장소를 가져오는 중…</p>}
          <CloneProjectForm
            formId={formId}
            pending={pending}
            url={url}
            dir={dir}
            valid={Boolean(cloneName)}
            onUrl={(value) => {
              clone.reset();
              setUrl(value);
            }}
            onDir={(value) => {
              clone.reset();
              setDirOverride(value);
            }}
            submit={submitClone}
          />
        </>
      ) : (
        <>
          {add.error && <ProjectError error={add.error} />}
          {add.isPending && <p role="status">프로젝트 추가 중…</p>}
          {scan.isPending && <p role="status">폴더를 검색하는 중…</p>}
          {scan.error && <ProjectError error={scan.error} retry={() => void scan.refetch()} />}
          {scan.isSuccess && candidates.length === 0 && <p>추가할 폴더가 없습니다. 경로를 직접 입력하세요.</p>}
          <ul className={s.list}>
            {candidates.map((candidate) => {
              const isAdded = addedPaths.includes(candidate.path);
              return (
                <li key={candidate.path}>
                  <Button
                    variant="ghost"
                    className={s.candidate}
                    disabled={pending || isAdded}
                    onClick={() => submit(candidate.path, true)}
                  >
                    <span>
                      {candidate.name}
                      <small className={s.path}>{candidate.path}</small>
                    </span>
                    <span className={s.candidateAction}>
                      {isAdded ? "추가됨" : candidate.isGit ? "Git · 추가" : "추가"}
                    </span>
                  </Button>
                </li>
              );
            })}
          </ul>
          <form
            id={formId}
            className={s.form}
            onSubmit={(event) => {
              event.preventDefault();
              submit(path);
            }}
          >
            <input
              className={s.input}
              aria-label="폴더 경로"
              value={path}
              disabled={pending}
              onChange={(event) => {
                add.reset();
                setPath(event.target.value);
              }}
              placeholder="/home/<user>/projects/..."
            />
          </form>
        </>
      )}
    </Dialog>
  );
}
