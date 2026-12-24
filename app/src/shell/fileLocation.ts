import { invoke } from "@tauri-apps/api/core";
import type { RpcClient } from "../rpc/client";
import type { LogSource } from "../rpc/gen/rpc";
export async function openFileLocation(
  client: RpcClient,
  location: {
    path: string;
    line: number;
    column?: number;
    source: LogSource;
  },
  editor: "vscode" | "cursor" = "vscode",
  /** Answers no once a later click replaced this one: its editor must not open over the later one. */
  isCurrent: () => boolean = () => true,
) {
  const resolved = await client.call("observe.resolve_location", {
    ...location,
    column: location.column ?? null,
  });
  if (!isCurrent()) return;
  if (!("__TAURI_INTERNALS__" in window)) throw new Error("파일 위치는 Windows 앱에서 외부 편집기로 열 수 있습니다.");
  await invoke("open_file_location", { editor, ...resolved });
}
