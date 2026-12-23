import type { QueryClient } from "@tanstack/react-query";
import type { Methods, Project } from "../../rpc/gen/rpc";
import { useToasts } from "../../ui";
import { isRegisteredProject, PROJECT_KEYS } from "./ProjectData";

/**
 * What the user is told about a project that was just added, and the lists that are read
 * again. `recent` names the paths added since a list that may not have them yet.
 */
export function announceProject(qc: QueryClient, project: Project, recent?: ReadonlySet<string>): void {
  const containsProject = (path: string) =>
    path !== project.path && project.path.startsWith(path === "/" ? "/" : `${path}/`);
  // A scan or clone may outlive the list that was visible at submit.
  const registered = qc.getQueryData<Methods["projects.list"]["result"]>(PROJECT_KEYS[0])?.items;
  if (
    registered?.some(({ path, id }) => containsProject(path) && isRegisteredProject(qc, id)) ||
    [...(recent ?? [])].some(containsProject)
  ) {
    useToasts.getState().push({
      tone: "info",
      title: "하위 프로젝트를 추가했습니다",
      body: `이 폴더에서 실행 중인 프로세스가 이제 ‘${project.name}’ 프로젝트에 표시될 수 있습니다.`,
    });
  }
  if (project.gitWarnings?.length) {
    useToasts.getState().push({
      tone: "warn",
      title: "외부 명령을 실행할 수 있는 Git 설정이 있습니다",
      body: `설정: ${project.gitWarnings.map((warning) => warning.key).join(", ")}. Git 작업 시 설정된 훅과 필터가 실행될 수 있습니다.`,
    });
  }
  // Successful registration never becomes a retryable mutation due to refresh failure.
  void qc.invalidateQueries({ queryKey: ["projects.list"] });
  void qc.invalidateQueries({ queryKey: ["projects.scan"] });
}
