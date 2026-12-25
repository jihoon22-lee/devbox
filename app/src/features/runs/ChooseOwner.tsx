import { type ReactNode, useState } from "react";
import type { RunOwner } from "../../rpc/gen/rpc";
import { Button, Dialog } from "../../ui";
import { AddProjectAction } from "../projects/AddProjectAction";
import { useProjectList } from "../projects/ProjectData";
import { ProjectError } from "../projects/ProjectError";
import { projectLabel } from "./overview";

/** Asks which project a new definition belongs to, without changing the scope of the list. */
export function ChooseOwner({
  home,
  onPick,
  onClose,
}: {
  home?: string;
  onPick: (owner: RunOwner) => void;
  onClose: () => void;
}): ReactNode {
  const list = useProjectList();
  const items = list.data?.items;
  const [chosen, setChosen] = useState<string>();
  const id = chosen ?? items?.[0]?.id ?? "";
  if (chosen === undefined && id) setChosen(id);
  if (chosen && items && !items.some((project) => project.id === chosen)) setChosen("");
  return (
    <Dialog
      open
      title="작업을 둘 프로젝트"
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onClick={onClose}>닫기</Button>
          <Button
            variant="primary"
            disabled={!id || !items || !!list.error}
            onClick={() => id && onPick({ kind: "project", id })}
          >
            계속
          </Button>
        </>
      }
    >
      {list.error && <ProjectError error={list.error} retry={() => void list.refetch()} />}
      {!items && !list.error && <p role="status">프로젝트 불러오는 중…</p>}
      {items?.length === 0 && <AddProjectAction />}
      {!!items?.length && (
        <select aria-label="프로젝트" value={id} onChange={(event) => setChosen(event.target.value)}>
          {!id && (
            <option value="" disabled>
              프로젝트를 다시 선택하세요
            </option>
          )}
          {items.map((project) => (
            <option key={project.id} value={project.id}>
              {projectLabel(project, items, home)}
            </option>
          ))}
        </select>
      )}
    </Dialog>
  );
}
