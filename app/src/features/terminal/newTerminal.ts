import { create } from "zustand";
import type { RpcClient } from "../../rpc/client";
import { activeSource, type StartSource } from "../../shell/startSource";

export interface NewTerminalRequest {
  at?: "auto" | "home" | { folder: string };
  /** Without it the shell in `beside`, and then the active pane. `null`: no active folder. */
  source?: StartSource | null;
  place?: "tab" | "right" | "down";
  /** The `targetKey` of the pane to split. */
  beside?: string;
  command?: string;
  /** Only named in notices; the session's title stays empty. */
  label?: string;
  attachZellij?: string;
}
interface Handler {
  open: (request: NewTerminalRequest) => Promise<boolean>;
  choose: (request: NewTerminalRequest) => void;
}

export const useNewTerminal = create<{ busy: boolean }>(() => ({ busy: false }));

// One main window per module. A window without `TerminalCommands` has no handler and creates nothing.
let handler: Handler | undefined;
export function handleNewTerminals(next: Handler): () => void {
  handler = next;
  return () => {
    if (handler === next) handler = undefined;
  };
}
export function openNewTerminal(request: NewTerminalRequest = {}): Promise<boolean> {
  return handler?.open(request) ?? Promise.resolve(false);
}
/** Opens the folder chooser. */
export function chooseNewTerminalFolder(request: NewTerminalRequest = {}): void {
  handler?.choose(request);
}

/** How the `targetKey` of a shell starts. */
const SHELL = "terminal:";

/** Where the folder comes from. A chosen folder wins; a zellij session and home take none. */
export function sourceFor({ at, source, beside, attachZellij }: NewTerminalRequest): StartSource | null {
  if (typeof at === "object") return { kind: "folder", path: at.folder };
  if (at === "home" || attachZellij !== undefined) return null;
  if (source !== undefined) return source;
  if (beside?.startsWith(SHELL)) return { kind: "terminal", id: beside.slice(SHELL.length) };
  return activeSource() ?? null;
}

/** A folder that must be asked again without the daemon having seen it. */
export class FolderProblem extends Error {}

export async function absoluteFolder(client: RpcClient, path: string): Promise<string> {
  if (path === "~" || path.startsWith("~/")) {
    const { homeDir } = await client.call("system.info", {});
    if (!homeDir) throw new FolderProblem("홈 폴더를 확인하지 못했습니다. /로 시작하는 경로를 입력해 주세요.");
    return homeDir + path.slice(1);
  }
  if (!path.startsWith("/")) throw new FolderProblem("/ 또는 ~로 시작하는 폴더 경로를 입력해 주세요.");
  return path;
}
