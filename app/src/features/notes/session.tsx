import { useEffect } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { mainWindow } from "../../shell/mainWindow";
import { useToasts } from "../../ui/Toast";
import { openTarget } from "../../workbench/open";
import { documentTarget } from "../../workbench/target";
import type { MoveIssue } from "../documents/effects";
import type { OfflineJournal } from "../documents/offlineJournal";
import { useDocuments } from "../documents/store";
import { listenRewrites } from "./rewrite";

function moveIssue(issue: MoveIssue) {
  if (!mainWindow()) return;
  const toasts = useToasts.getState();
  const open = async () => {
    const kept = issue.status === "conflict" ? issue.kept : await issue.read().catch(() => undefined);
    if (!kept) {
      toasts.push({
        tone: "danger",
        title: "초안을 읽지 못했습니다. 잠시 뒤 다시 시도하세요.",
        action: { label: "다시 시도", run: open },
      });
      return;
    }
    toasts.dismiss(id);
    if (!kept.length) toasts.push({ tone: "info", title: "이전 위치에 남은 초안이 없습니다" });
    for (const [i, key] of kept.entries()) openTarget(documentTarget(key), { show: i === 0 ? "focus" : "behind" });
  };
  const id = toasts.push({
    tone: "danger",
    title:
      issue.status === "conflict"
        ? "이동 중에 초안이 달라져 원래 위치에 남겨 두었습니다"
        : "이동한 문서의 초안을 옮기지 못했습니다",
    body: "이전 위치와 새 위치의 문서를 각각 열어 복구할 초안을 확인하세요.",
    action: issue.status === "failed" || issue.kept.length ? { label: "이전 위치의 초안 열기", run: open } : undefined,
  });
}

/**
 * Binds this window's document store to the daemon session and answers `notes.rewrite_request`
 * for the notes it holds. Mounted once per window (main and popouts) through `NotesCommands`.
 */
export function NotesSession({ journal, windowId }: { journal?: OfflineJournal; windowId?: string }) {
  const { client } = useRpcSession();
  useEffect(() => {
    const disconnect = useDocuments.getState().connect(client, {
      moveIssue,
      ...(journal ? { journal } : {}),
      ...(windowId ? { windowId } : {}),
    });
    const stopRewrites = listenRewrites(client);
    return () => {
      stopRewrites();
      disconnect();
    };
  }, [client, journal, windowId]);
  return null;
}
