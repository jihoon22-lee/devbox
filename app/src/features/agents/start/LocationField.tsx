import { useEffect, useId, useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { shortFolder } from "../../../shell/homePath";
import { Button, Select } from "../../../ui";
import { FolderDialog } from "../../folders/FolderDialog";
import { AddProjectAction, useNoRegisteredProjects } from "../../projects/AddProjectAction";
import { useProjectData } from "../../projects/ProjectData";
import { absoluteFolder, FolderProblem } from "../../terminal/newTerminal";
import { useAgentSummary } from "../AgentData";
import s from "../Agents.module.css";
import { numbered, shown } from "../chat/unseen";
import type { StartDraft } from "./startDraft";
import { inProject, workFolderTask } from "./startPlace";

const PLACES = [
  { kind: "managed", label: "독립 폴더", note: "새 폴더를 만들어 시작합니다. 작업을 끝내도 폴더는 남습니다." },
  { kind: "directory", label: "폴더 선택", note: "고른 폴더에서 바로 시작합니다." },
  { kind: "project", label: "프로젝트", note: "프로젝트 폴더에서 바로 시작합니다." },
  { kind: "worktree", label: "작업 폴더", note: "Git 작업 폴더와 새 브랜치를 만들어 시작합니다." },
] as const;
const NONE = "__none__";

interface Props {
  draft: StartDraft;
  onChange: (patch: Partial<StartDraft>) => void;
  disabled: boolean;
  /** Why the shell's folder is not there yet. */
  problem: string;
  /** What the daemon said about the folder. */
  refused?: string;
  /** The project a filled or stored draft came with. */
  draftProject: string | null;
  /** A folder was confirmed in the chooser. */
  onFolderChosen: () => void;
}

/** Where the task starts, and what each place needs. */
export function LocationField({ draft, onChange, disabled, problem, refused, draftProject, onFolderChosen }: Props) {
  const uid = useId();
  const client = useRpc();
  const projects = useProjectData();
  const noProjects = useNoRegisteredProjects();
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const tasks = useAgentSummary()?.tasks;
  const [choosing, setChoosing] = useState(false);
  const chosen = useRef(false);
  // The chooser gives no focus back after a confirm; this runs once it is gone.
  useEffect(() => {
    if (!choosing && chosen.current) {
      chosen.current = false;
      onFolderChosen();
    }
  }, [choosing, onFolderChosen]);
  const items = projects.data?.items ?? [];
  const project = items.find((item) => item.id === draft.projectId);
  const options = items.map((item) => ({ value: item.id, label: shown(item.name) }));
  const sharing = draft.kind === "directory" ? workFolderTask(tasks ?? [], draft.path) : undefined;
  // An unread list, or one that failed to refresh, cannot say the linked project is gone: it stays linked.
  const read = !!projects.data && !projects.isError;
  const kept = read || project ? null : draft.projectId;
  const link = read ? (project?.id ?? NONE) : (draft.projectId ?? NONE);
  const links = [{ value: NONE, label: "없음" }, ...options];
  if (kept) links.push({ value: kept, label: "지금 연결한 프로젝트" });
  const submit = async (path: string) => {
    try {
      const folder = await absoluteFolder(client, path.trim());
      chosen.current = true;
      onChange({ path: folder });
      setChoosing(false);
    } catch (error) {
      return error instanceof FolderProblem ? error.message : "폴더를 확인하지 못했습니다. 다시 시도해 주세요.";
    }
  };
  return (
    <fieldset className={s.places} disabled={disabled}>
      <legend>위치</legend>
      <div className={s.choices}>
        {PLACES.map((place) => (
          <label key={place.kind} className={s.check}>
            <input
              type="radio"
              name={`${uid}-place`}
              checked={draft.kind === place.kind}
              onChange={() => onChange({ kind: place.kind })}
            />
            {place.label}
          </label>
        ))}
      </div>
      <p className={s.muted}>{PLACES.find((place) => place.kind === draft.kind)?.note}</p>
      {draft.kind === "directory" && (
        <>
          <div className={s.folder}>
            {draft.path && <span title={numbered(draft.path)}>{numbered(shortFolder(draft.path, home))}</span>}
            <Button size="sm" onClick={() => setChoosing(true)}>
              폴더 바꾸기
            </Button>
          </div>
          {!draft.path && <p role="status">{problem || "[폴더 바꾸기]로 폴더를 선택해 주세요."}</p>}
          {refused && <p role="alert">{refused}</p>}
          {sharing && <p role="status">작업 {shown(sharing.title)}의 작업 폴더입니다. 같은 브랜치를 함께 고칩니다.</p>}
        </>
      )}
      <div className={`${s.field} ${s.half}`}>
        <label htmlFor={`${uid}-project`}>{inProject(draft.kind) ? "프로젝트" : "프로젝트 연결"}</label>
        {inProject(draft.kind) ? (
          <Select
            id={`${uid}-project`}
            className={s.control}
            label="프로젝트"
            value={project?.id ?? ""}
            onChange={(projectId) => onChange({ projectId })}
            disabled={disabled}
            options={options}
          />
        ) : (
          <Select
            id={`${uid}-project`}
            className={s.control}
            label="프로젝트 연결"
            value={link}
            onChange={(value) => onChange({ projectId: value === NONE ? null : value })}
            disabled={disabled}
            options={links}
          />
        )}
      </div>
      {!inProject(draft.kind) && projects.isError && <p role="status">프로젝트 목록을 불러오지 못했습니다.</p>}
      {inProject(draft.kind) && (
        <>
          {draftProject && draft.projectId === draftProject && read && !project && (
            <p role="status">초안의 프로젝트가 목록에 없습니다.</p>
          )}
          {noProjects && (
            <>
              <p>에이전트 작업을 만들 프로젝트를 등록해 주세요.</p>
              <AddProjectAction onAdded={(projectId) => onChange({ projectId })} />
            </>
          )}
          {!project && items.length > 0 && <p>에이전트 작업을 만들 프로젝트를 선택해 주세요.</p>}
        </>
      )}
      {choosing && (
        // Portaled dialog events bubble through React; keep them away from the task form.
        <span
          style={{ display: "contents" }}
          onSubmit={(event) => event.stopPropagation()}
          onKeyDown={(event) => event.stopPropagation()}
        >
          <FolderDialog
            title="폴더 선택"
            confirmLabel="선택"
            initial={draft.path || "~"}
            onSubmit={submit}
            onClose={() => setChoosing(false)}
          />
        </span>
      )}
    </fieldset>
  );
}
