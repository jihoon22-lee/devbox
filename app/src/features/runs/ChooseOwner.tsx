import { type ReactNode, useState } from "react";
import type { RunOwner } from "../../rpc/gen/rpc";
import { Button, Dialog } from "../../ui";
import { AddProjectAction } from "../projects/AddProjectAction";
import { useProjectList } from "../projects/ProjectData";
import { ProjectError } from "../projects/ProjectError";

/** Asks which project a new definition belongs to, without changing the scope of the list. */
export function ChooseOwner({
  onPick,
  onClose,
}: {
  onPick: (owner: RunOwner) => void;
  onClose: () => void;
}): ReactNode {
  const list = useProjectList();
  const items = list.data?.items;
  const [chosen, setChosen] = useState("");
  const id = items?.some((project) => project.id === chosen) ? chosen : items?.[0]?.id;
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
          <Button variant="primary" disabled={!id} onClick={() => id && onPick({ kind: "project", id })}>
            계속
          </Button>
        </>
      }
    >
      {list.error && <ProjectError error={list.error} retry={() => void list.refetch()} />}
      {!items && !list.error && <p role="status">프로젝트 불러오는 중…</p>}
      {items?.length === 0 && <AddProjectAction />}
      {id && (
        <select aria-label="프로젝트" value={id} onChange={(event) => setChosen(event.target.value)}>
          {items?.map((project) => (
            <option key={project.id} value={project.id}>
              {project.name}
            </option>
          ))}
        </select>
      )}
    </Dialog>
  );
}
