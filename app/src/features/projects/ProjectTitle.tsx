import { ChevronDown } from "lucide-react";
import { Button } from "../../ui";
import { ProjectDataBoundary, useProjectData } from "./ProjectData";
import s from "./Projects.module.css";
import { useCurrentProject } from "./store";

export function ProjectTitle({ onOpen }: { onOpen: () => void }) {
  return (
    <ProjectDataBoundary>
      <Title onOpen={onOpen} />
    </ProjectDataBoundary>
  );
}
function Title({ onOpen }: { onOpen: () => void }) {
  const id = useCurrentProject((state) => state.id);
  const unlinked = useCurrentProject((state) => state.unlinked);
  const list = useProjectData();
  const project = list.data?.items.find((item) => item.id === id);
  // A chosen project whose name is not known yet is never shown as another scope.
  const name = id ? (project?.name ?? (list.isError ? "프로젝트" : "프로젝트 확인 중…")) : unlinked ? "미연결" : "전체";
  return (
    <Button
      variant="ghost"
      size="sm"
      className={s.titleTrigger}
      onClick={onOpen}
      aria-label="프로젝트 전환"
      title={project?.name}
    >
      <span className={s.titleName}>{name}</span>
      <ChevronDown size={14} />
    </Button>
  );
}
