import { type Query, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { Methods } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useKept, useKeptRef } from "../../workbench/kept";

export type FolderTarget = Methods["folders.open"]["params"];
type View = Methods["folders.open"]["result"];

/** Whether a cached query reads this view. */
export function readsView(query: Query, view: string) {
  const [method, params] = query.queryKey as [unknown, { view?: string }?];
  return String(method).startsWith("folders.") && params?.view === view;
}

/**
 * One opening of a task's or a shell's folder. `folders.open` is deliberately not a query: a
 * reconnect fetches every query again, and the screen would silently show wherever the shell
 * has moved to. `target` is read once; mount again for another one.
 *
 * All of it is kept with the pane (`useKept`): a hidden tab shows the same view again without opening
 * it anew, and an answer that arrives meanwhile is not lost.
 */
export function useFolderView(target: FolderTarget): {
  view?: View;
  notice?: string;
  error?: RpcError;
  /** A read answered not_found or gone. */
  lost(cause?: RpcError): void;
  reopen(): void;
} {
  const { client, state } = useRpcSession();
  const qc = useQueryClient();
  const [asked] = useState(target);
  const [request, setRequest] = useKept<{ n: number; from?: View }>("folder.request", { n: 0 });
  const [view, setView] = useKept<View | undefined>("folder.view", undefined);
  const [notice, setNotice] = useKept<string | undefined>("folder.notice", undefined);
  const [error, setError] = useKept<RpcError | undefined>("folder.error", undefined);
  const sent = useKeptRef("folder.sent", -1);
  const shown = useKeptRef<View | undefined>("folder.shown", undefined);
  const lostView = useKeptRef<string | undefined>("folder.lost", undefined);
  /** The view that `lost` opened; until it answers a read, losing it too stops the retries. */
  const reopened = useKeptRef<string | undefined>("folder.reopened", undefined);

  useEffect(() => {
    if (state !== "ready" || sent.current === request.n) return;
    sent.current = request.n;
    void client.call("folders.open", asked).then(
      (next) => {
        if (sent.current !== request.n) return;
        shown.current = next;
        reopened.current = request.from ? next.id : undefined;
        setView(next);
        setNotice(request.from && request.from.path !== next.path ? "지금 폴더로 다시 열었습니다." : undefined);
      },
      (failure: RpcError) => {
        if (sent.current !== request.n) return;
        // A lost view is dead; one the user wanted to replace still works.
        if (request.from || (shown.current && shown.current.id === lostView.current)) {
          shown.current = undefined;
          setView(undefined);
        }
        setError(failure);
      },
    );
  }, [client, state, request, asked, sent, shown, lostView, reopened, setView, setNotice, setError]);

  // Noted as it happens: a restarted daemon empties the cache before the reads fail.
  useEffect(
    () =>
      qc.getQueryCache().subscribe((event) => {
        if (event.type !== "updated" || event.action.type !== "success") return;
        if (reopened.current && readsView(event.query, reopened.current)) reopened.current = undefined;
      }),
    [qc, reopened],
  );

  const ask = useCallback(
    (from?: View) => {
      setError(undefined);
      setNotice(undefined);
      setRequest(({ n }) => ({ n: n + 1, from }));
    },
    [setError, setNotice, setRequest],
  );
  const lost = useCallback(
    (cause?: RpcError) => {
      const dead = shown.current;
      // Several reads of one view fail together.
      if (!dead || lostView.current === dead.id) return;
      lostView.current = dead.id;
      if (reopened.current === dead.id) {
        shown.current = undefined;
        setView(undefined);
        setNotice(undefined);
        setError(cause ?? new RpcError("folders.not_found"));
        return;
      }
      ask(dead);
    },
    [ask, shown, lostView, reopened, setView, setNotice, setError],
  );
  const reopen = useCallback(() => ask(), [ask]);
  return { view, notice, error, lost, reopen };
}
