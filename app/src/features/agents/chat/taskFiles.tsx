// Which file a path of a conversation leads to, and where it is opened. The paths come from a tool and are not
// trusted: what does not lie in the work folder is never opened, only copied.
import { createContext, type ReactNode, useContext, useEffect, useMemo, useRef } from "react";
import { RpcError } from "../../../rpc/client";
import { useRpc } from "../../../rpc/RpcProvider";
import { mainWindow } from "../../../shell/mainWindow";
import { useToasts } from "../../../ui";
import { validCodeKey } from "../../source/editor/location";
import { openFile } from "../../source/openFile";
import type { AgentTask } from "../model";
import { numbered } from "./unseen";

export interface TaskFiles {
  /** The path as seen from the work folder. `undefined`: outside of it, or a name that cannot be opened. */
  inside(path: string): string | undefined;
  /** Opens a path that `inside` gave. */
  open(path: string, line?: number): boolean | void;
  /** Shows that file in [변경]. Only a task with a base branch has it. */
  review?(path: string): void;
  turn?(id: string): void;
  /** [파일] also for a registered project, so that the next selection returns to this task. */
  quote?(path: string, line: number, replaceId: string): void;
}
interface Ways extends TaskFiles {
  /** A path in an answer was pressed. It is looked at only now. */
  press?(path: string, line?: number): void;
}

/** Another folder than this one, whatever follows: a home, a share, a drive, an address. */
const ELSEWHERE = /^(?:~|\\|[a-z]:|[a-z][a-z0-9+.-]*:\/\/)/i;

function resolved(path: string): string[] {
  const parts: string[] = [];
  for (const part of path.split("/")) {
    if (part === "..") parts.pop();
    else if (part && part !== ".") parts.push(part);
  }
  return parts;
}

export function inside(workdir: string, path: string): string | undefined {
  // `\u{` is how the daemon writes a character that is not seen: the real name is another one.
  if (ELSEWHERE.test(path) || path.includes("\\u{") || numbered(path) !== path) return undefined;
  const folder = resolved(workdir);
  const parts = resolved(path.startsWith("/") ? path : `${workdir}/${path}`);
  if (folder.some((part, at) => parts[at] !== part)) return undefined;
  const rest = parts.slice(folder.length).join("/");
  return validCodeKey({ root: "project:-", path: rest }) ? rest : undefined;
}

export const TaskFilesContext = createContext<Ways>({ inside: () => undefined, open: () => {} });
export const useTaskFiles = (): TaskFiles => useContext(TaskFilesContext);
/** For the paths in a text of the tool. `undefined`: they are no buttons. */
export const usePressPath = () => useContext(TaskFilesContext).press;

/** What is copied: a line break that is pasted into a shell would run what stands before it. */
export const copied = numbered;

async function copyPath(path: string) {
  const { push } = useToasts.getState();
  try {
    await navigator.clipboard.writeText(copied(path));
    push({ tone: "info", title: "작업 폴더 밖이라 열지 않고 경로를 복사했습니다" });
  } catch {
    push({ tone: "warn", title: "작업 폴더 밖이라 열지 않았습니다", body: "경로를 복사하지 못했습니다." });
  }
}

/** Gives the rows of a task's conversation the ways to its files. */
export function TaskFilesProvider({
  task,
  show,
  turn,
  children,
}: {
  task: AgentTask;
  /** Shows the file in that tab of the task. */
  show(tab: "files" | "changes", path: string, line?: number, replaceId?: string): void;
  turn?(id: string): void;
  children: ReactNode;
}): ReactNode {
  const client = useRpc();
  const latest = useRef(show);
  latest.current = show;
  const selectTurn = useRef(turn);
  selectTurn.current = turn;
  const hasTurns = !!turn;
  const shown = useRef(false);
  useEffect(() => {
    shown.current = true;
    return () => {
      shown.current = false;
    };
  }, []);
  const { id, workdir, location, projectId, baseBranch } = task;
  // The same one while the task goes on, or every row would be drawn again.
  const ways = useMemo((): Ways => {
    const within = (path: string) => inside(workdir, path);
    const open = (path: string, line?: number) => {
      // A work folder of its own holds other files than the project of that name.
      if (location === "project" && projectId !== null && mainWindow())
        return openFile(
          { root: `project:${projectId}`, path },
          { place: "preview", show: "focus", location: line ? { line, column: 1 } : undefined },
        );
      else latest.current("files", path, line);
    };
    const missing = async (path: string) => {
      try {
        const { id: view } = await client.call("folders.open", { task: id });
        await client.call("folders.read", { view, path });
        return false;
      } catch (error) {
        return error instanceof RpcError && error.code === "folders.entry_not_found";
      }
    };
    const press = async (path: string, line?: number) => {
      const whole = within(path);
      const hash = path.lastIndexOf("#");
      const bare = hash > 0 ? within(path.slice(0, hash)) : undefined;
      const first = whole ?? bare;
      if (first === undefined) return copyPath(path);
      // `a.md#usage` is a file of that name or a place in `a.md`: only the folder knows.
      const found = bare !== undefined && bare !== first && (await missing(first)) ? bare : first;
      // Whoever has left the conversation in the meantime is not taken along.
      if (shown.current) open(found, line);
    };
    return {
      inside: within,
      quote: (path, line, replaceId) => latest.current("files", path, line, replaceId),
      open,
      turn: hasTurns ? (id) => selectTurn.current?.(id) : undefined,
      review: baseBranch === null ? undefined : (path) => latest.current("changes", path),
      press: (path, line) => void press(path, line),
    };
  }, [client, id, workdir, location, projectId, baseBranch, hasTurns]);
  return <TaskFilesContext.Provider value={ways}>{children}</TaskFilesContext.Provider>;
}
