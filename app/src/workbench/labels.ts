import { queryOptions, useQueries } from "@tanstack/react-query";
import { useAgentSummary } from "../features/agents/AgentData";
import { useDeleted } from "../features/agents/history/deleted";
import { inOneLine } from "../features/agents/history/historyText";
import { folderOf, stem } from "../features/notes/notePaths";
import { useOptionalProjectData, useProjectList } from "../features/projects/ProjectData";
import { ownerOf, projectOf } from "../features/runs/owner";
import { useBells } from "../features/terminal/focus";
import { linkName } from "../features/terminal/linkName";
import { type Session, useSessions } from "../features/terminal/useSessions";
import type { RpcClient, RpcError } from "../rpc/client";
import type { AgentTask } from "../rpc/gen/rpc";
import { useRpcSession } from "../rpc/RpcProvider";
import { type Tab, targetsIn } from "./layout";
import { shellOf, type Target, type TargetOf, targetKey } from "./target";

/** `mark` is the accessible name of a dot, such as "터미널 벨". */
export interface Label {
  title: string;
  project?: string;
  folder?: string;
  mark?: string;
}

const PAGES = {
  "agents-grid": "에이전트 격자",
  "agents-history": "지난 대화",
  system: "시스템 상태",
  tools: "도구",
  search: "통합 검색",
  settings: "설정",
};

/**
 * The name of one target, read once per tab. The key is its own: a `runtime.changed` must not read
 * the name of every run tab again.
 */
export const nameQuery = (client: RpcClient, target: TargetOf<"run" | "container">) =>
  queryOptions({
    queryKey: ["pane.name", target.kind, target.id],
    queryFn: async ({ signal }): Promise<{ title: string; projectId?: string } | null> => {
      if (target.kind === "run") {
        const { run } = await client.call("runtime.get", { runId: target.id }, { signal });
        return { title: run.defId, projectId: projectOf(ownerOf(run)) };
      }
      const { items } = await client.call("runtime.containers", {}, { signal });
      const found = items.find((row) => row.id === target.id);
      return found ? { title: found.name } : null;
    },
    staleTime: Number.POSITIVE_INFINITY,
    networkMode: "always",
    retry: false,
  });

/**
 * A task that the list does not have. The question is the one of its pane, so that a new title and a deleted record
 * change its tab too.
 */
const taskQuery = (client: RpcClient, id: string) =>
  queryOptions<AgentTask, RpcError>({
    queryKey: ["agents.get", { id }],
    queryFn: ({ signal }) => client.call("agents.get", { id }, { signal }),
    networkMode: "always",
    retry: false,
  });

/** The task whose title names a target. */
function taskOf(target: Target): string | undefined {
  if (target.kind === "agent") return target.id;
  return target.kind === "folder" && "task" in target ? target.task : undefined;
}

/** The name of a target without one of its own to read. */
function labelOf(target: Target): Label {
  switch (target.kind) {
    case "page":
      return { title: PAGES[target.name] };
    case "document":
      // From the path alone: reading the whole note tree for a name is not worth it.
      return {
        title: target.root === "vault" ? stem(target.path) : target.path.split("/").at(-1)!,
        folder: folderOf(target.path) || undefined,
      };
    case "source":
      return { title: "Git 도구" };
    default:
      return {
        title: {
          terminal: "터미널",
          agent: "에이전트 작업",
          run: "실행",
          container: "컨테이너",
          folder: "폴더",
          empty: "첫 화면",
          unknown: "열 수 없는 탭",
        }[target.kind],
      };
  }
}

/** A shell is named by its title; equal titles are told apart by their project and then their folder. */
function shellLabel(session: Session, projects: Parameters<typeof linkName>[0], rang: boolean): Label {
  const path = session.currentPath ?? session.cwd;
  return {
    title: session.title || "터미널",
    project: session.projectId ? linkName(projects, session.projectId) : undefined,
    folder: path.split("/").filter(Boolean).at(-1),
    mark: rang ? "터미널 벨" : undefined,
  };
}

export function useLabels(targets: Target[]): Map<string, Label> {
  const { client, state } = useRpcSession();
  const read = targets.filter(
    (target): target is TargetOf<"run" | "container"> => target.kind === "run" || target.kind === "container",
  );
  const names = useQueries({
    queries: read.map((target) => ({ ...nameQuery(client, target), enabled: state === "ready" })),
  });
  const titles = new Map(read.map((target, index) => [targetKey(target), names[index]!.data?.title]));
  const shells = targets.some((target) => shellOf(target) !== undefined);
  const sessions = useSessions({ enabled: shells, poll: false });
  const shared = useOptionalProjectData();
  const ofProject = (target: Target) =>
    target.kind === "source" || (target.kind === "document" && target.root !== "vault");
  const own = useProjectList((shells || targets.some(ofProject)) && !shared);
  const bells = useBells((state) => state.bells);
  const agents = useAgentSummary();
  const forgotten = useDeleted();
  const known = new Map(agents?.tasks.map((task) => [task.id, task.title]));
  // Once the list is there: most tabs are of tasks that it has.
  const unlisted = agents?.list.data
    ? [...new Set(targets.flatMap((target) => taskOf(target) ?? []))].filter((id) => !known.has(id))
    : [];
  const past = useQueries({
    queries: unlisted.map((id) => ({ ...taskQuery(client, id), enabled: state === "ready" })),
  });
  unlisted.forEach((id, index) => {
    const { data, error } = past[index]!;
    // What was read before a record was deleted names nothing any more.
    if (data && !forgotten.has(id) && error?.code !== "agents.not_found" && error?.code !== "agents.task_deleted")
      known.set(id, data.title);
  });
  return new Map(
    targets.map((target) => {
      const session = sessions.items.find((item) => item.id === shellOf(target));
      let label = session ? shellLabel(session, shared ?? own, !!bells[session.id]) : labelOf(target);
      if (session && target.kind === "folder") label = { title: `${session.title || "터미널"} 폴더` };
      if (ofProject(target)) {
        const projectId = target.kind === "source" ? target.projectId : (target as TargetOf<"document">).root.slice(8);
        label = { ...label, project: linkName(shared ?? own, projectId) };
      }
      // A task's pane and its folder go by the task's title.
      const named = known.get(taskOf(target) ?? "");
      if (named) label = { title: target.kind === "folder" ? `${inOneLine(named)} 폴더` : inOneLine(named) };
      const title = titles.get(targetKey(target));
      return [targetKey(target), title ? { ...label, title } : label];
    }),
  );
}

/** Titles of a row of tabs: equal ones get their project, and then their folder. */
export function tabNames(labels: Label[]): string[] {
  let names = labels.map((label) => label.title);
  for (const field of ["project", "folder"] as const) {
    const count = new Map<string, number>();
    for (const name of names) count.set(name, (count.get(name) ?? 0) + 1);
    names = names.map((name, index) => {
      const more = labels[index]![field];
      return more && count.get(name)! > 1 ? `${name} · ${more}` : name;
    });
  }
  return names;
}

/** What the row of tabs calls each tab: its first pane, and how many more it has. */
export function tabTitles(tabs: Tab[], labels: Map<string, Label>): string[] {
  const targets = tabs.map((tab) => targetsIn(tab.root));
  const names = tabNames(targets.map((panes) => labels.get(targetKey(panes[0]!))!));
  return names.map((name, index) => (targets[index]!.length > 1 ? `${name} +${targets[index]!.length - 1}` : name));
}
