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

/** Keep one action for the window. A closed folder may be impossible to
 * navigate to, so a rejected open must leave the rest of the keys reachable. */
function moveIssues() {
  const toasts = useToasts.getState();
  let current: { id: number; pending: MoveIssue[] } | undefined;
  const visible = (id: number) => useToasts.getState().items.some((item) => item.id === id);
  return (issue: MoveIssue) => {
    if (!mainWindow()) return;
    const title =
      issue.status === "conflict"
        ? "이동 중에 초안이 달라져 원래 위치에 남겨 두었습니다"
        : "이동한 문서의 초안을 옮기지 못했습니다";
    if (issue.status === "conflict" && !issue.kept.length) {
      toasts.push({ tone: "danger", title: "이전 위치의 초안 정리를 마치지 못했습니다" });
      return;
    }
    if (current && visible(current.id)) {
      current.pending.push(issue);
      return;
    }
    const pending = [issue];
    let opening = false;
    const open = async () => {
      if (opening) return;
      opening = true;
      let opened = false;
      try {
        while (pending.length) {
          const next = pending[0]!;
          const keys = next.status === "conflict" ? next.kept : await next.read().catch(() => undefined);
          if (!visible(id)) return;
          if (!keys) {
            toasts.push({ tone: "warn", title: "초안을 읽지 못했습니다. 잠시 뒤 다시 시도하세요." });
            return;
          }
          for (const [i, key] of keys.entries()) {
            if (!openTarget(documentTarget(key), { show: opened ? "behind" : "focus" })) {
              pending[0] = { status: "conflict", kept: keys.slice(i) };
              return;
            }
            opened = true;
          }
          pending.shift();
        }
        toasts.dismiss(id);
        if (!opened) toasts.push({ tone: "info", title: "이전 위치에 남은 초안이 없습니다" });
      } finally {
        opening = false;
      }
    };
    const id = toasts.push({
      tone: "danger",
      title,
      body: "이전 위치와 새 위치의 문서를 각각 열어 복구할 초안을 확인하세요.",
      persistent: true,
      action: { label: "이전 위치의 초안 열기", run: open },
    });
    current = { id, pending };
  };
}

/**
 * Binds this window's document store to the daemon session and answers `notes.rewrite_request`
 * for the notes it holds. Mounted once per window (main and popouts) through `NotesCommands`.
 */
export function NotesSession({ journal, windowId }: { journal?: OfflineJournal; windowId?: string }) {
  const { client } = useRpcSession();
  useEffect(() => {
    const disconnect = useDocuments.getState().connect(client, {
      moveIssue: moveIssues(),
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
