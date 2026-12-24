import { useQueryClient } from "@tanstack/react-query";
import type { RpcError } from "../../rpc/client";
import { messageFor } from "../../rpc/messages";
import { useRpcMutation } from "../../rpc/query";
import { useToasts } from "../../ui";
import { useAgentSummary } from "../agents/AgentData";
import { announceProject } from "../projects/announceProject";
import { useOptionalProjectData, useProjectList } from "../projects/ProjectData";

const inside = (path: string, folder: string) =>
  path === folder || path.startsWith(folder === "/" ? "/" : `${folder}/`);

/** A task's work folder is a child of a `*-agents` folder, as the project scan has it. */
const inWorkFolders = (path: string) =>
  path
    .split("/")
    .slice(0, -1)
    .some((name) => name.endsWith("-agents"));

/** Registering the viewed folder as a project. The list scope and tabs stay where they are. */
export function useRegisterFolder(): {
  /** False inside a registered project or a work folder, and while the projects or the tasks are unknown. */
  offered(path: string): boolean;
  register(path: string): Promise<void>;
  pending: boolean;
} {
  const shared = useOptionalProjectData();
  const own = useProjectList(!shared);
  const projects = (shared ?? own).data?.items;
  // The list the app already holds: Devbox removes a work folder later, so it is never a project.
  const tasks = useAgentSummary()?.list.data?.items;
  const add = useRpcMutation("projects.add");
  const qc = useQueryClient();
  return {
    offered: (path) =>
      !!projects &&
      !!tasks &&
      !inWorkFolders(path) &&
      !projects.some((project) => inside(path, project.path)) &&
      !tasks.some((task) => task.worktreePath && inside(path, task.worktreePath)),
    register: async (path) => {
      try {
        const project = await add.mutateAsync({ path });
        useToasts.getState().push({
          tone: "ok",
          title: `프로젝트로 등록했습니다: ${project.name}`,
          body: "이미 연 작업과 터미널은 그대로입니다. 새로 시작하는 작업부터 프로젝트의 설정을 씁니다.",
        });
        announceProject(qc, project);
      } catch (error) {
        const { code, detail } = error as RpcError;
        const message = messageFor(code, detail);
        useToasts.getState().push({ tone: "danger", title: message.title, body: message.action });
      }
    },
    pending: add.isPending,
  };
}
