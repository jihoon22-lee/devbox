import { useEffect, useRef } from "react";
import type { RpcClient } from "../../rpc/client";
import type { DocKey, LogSource } from "../../rpc/gen/rpc";
import { openFileLocation } from "../../shell/fileLocation";
import { resolveSourceLocation } from "../source/openLocation";

export type LogEditorTarget = "devbox" | "vscode" | "cursor";
export type OpenCodeLocation = (key: DocKey, location: { line: number; column?: number }) => void;

export async function openLogLocation(
  client: RpcClient,
  projectId: string,
  location: { path: string; line: number; column?: number; source: LogSource },
  editor: LogEditorTarget,
  onOpenCode?: OpenCodeLocation,
  isCurrent: () => boolean = () => true,
) {
  if (editor === "devbox" && onOpenCode) {
    const resolved = await resolveSourceLocation(client, projectId, location);
    if (isCurrent()) onOpenCode(resolved.key, resolved.location);
    return;
  }
  await openFileLocation(client, projectId, location, editor === "devbox" ? "vscode" : editor);
}

/** Guard async log-location opens against unmount and superseded clicks before navigating. */
export function useLogLocationOpener(
  client: RpcClient,
  projectId: string,
  editor: LogEditorTarget,
  onOpenCode?: OpenCodeLocation,
) {
  const request = useRef(0);
  useEffect(
    () => () => {
      request.current += 1;
    },
    [],
  );
  return (location: { path: string; line: number; column?: number; source: LogSource }) => {
    const own = ++request.current;
    return openLogLocation(client, projectId, location, editor, onOpenCode, () => request.current === own);
  };
}
