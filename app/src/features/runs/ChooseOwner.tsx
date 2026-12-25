import { type ReactNode, useState } from "react";
import type { RunOwner } from "../../rpc/gen/rpc";
import { Button, Dialog } from "../../ui";
import { AddProjectAction } from "../projects/AddProjectAction";
import { useProjectList } from "../projects/ProjectData";
import { ProjectError } from "../projects/ProjectError";
import { ownerKey, projectLabel } from "./overview";

const PERSONAL: RunOwner = { kind: "personal" };

/** Asks where a new definition is kept, without changing the scope of the list. */
export function ChooseOwner({
  home,
  initial = PERSONAL,
  onPick,
  onClose,
}: {
  home?: string;
  initial?: RunOwner;
  onPick: (owner: RunOwner) => void;
  onClose: () => void;
}): ReactNode {
  const list = useProjectList();
  const items = list.data?.items;
  const [chosen, setChosen] = useState<RunOwner | undefined>(initial);
  const places: { owner: RunOwner; name: string }[] = [
    { owner: PERSONAL, name: "개인 (이 PC에만 저장)" },
    ...(items ?? []).map((project) => ({
      owner: { kind: "project" as const, id: project.id },
      name: projectLabel(project, items ?? [], home),
    })),
  ];
  const found = chosen && places.find((place) => ownerKey(place.owner) === ownerKey(chosen));
  if (chosen && items && !found) setChosen(undefined);
  const reading = !items && !list.error;
  const place = chosen?.kind === "project" && list.error ? undefined : found;
  return (
    <Dialog
      open
      title="작업을 둘 곳"
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onClick={onClose}>닫기</Button>
          <Button variant="primary" disabled={!place} onClick={() => place && onPick(place.owner)}>
            계속
          </Button>
        </>
      }
    >
      {list.error && <ProjectError error={list.error} retry={() => void list.refetch()} />}
      {reading && <p role="status">프로젝트 불러오는 중…</p>}
      {(!reading || place) && (
        <select
          aria-label="작업을 둘 곳"
          value={place ? ownerKey(place.owner) : ""}
          onChange={(event) => setChosen(places.find((item) => ownerKey(item.owner) === event.target.value)?.owner)}
        >
          {!place && (
            <option value="" disabled>
              프로젝트를 다시 선택하세요
            </option>
          )}
          {places.map((item) => (
            <option key={ownerKey(item.owner)} value={ownerKey(item.owner)}>
              {item.name}
            </option>
          ))}
        </select>
      )}
      {items?.length === 0 && <AddProjectAction onAdded={(id) => setChosen({ kind: "project", id })} />}
    </Dialog>
  );
}
