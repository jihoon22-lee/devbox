import { type Query, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { Methods } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";

type FolderTarget = Methods["folders.open"]["params"];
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
  const [request, setRequest] = useState<{ n: number; from?: View }>({ n: 0 });
  const [view, setView] = useState<View>();
  const [notice, setNotice] = useState<string>();
  const [error, setError] = useState<RpcError>();
  const sent = useRef(-1);
  const shown = useRef<View>(undefined);
  const lostView = useRef<string>(undefined);
  /** The view that `lost` opened; until it answers a read, losing it too stops the retries. */
  const reopened = useRef<string>(undefined);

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
  }, [client, state, request, asked]);

  // Noted as it happens: a restarted daemon empties the cache before the reads fail.
  useEffect(
    () =>
      qc.getQueryCache().subscribe((event) => {
        if (event.type !== "updated" || event.action.type !== "success") return;
        if (reopened.current && readsView(event.query, reopened.current)) reopened.current = undefined;
      }),
    [qc],
  );

  const ask = useCallback((from?: View) => {
    setError(undefined);
    setNotice(undefined);
    setRequest(({ n }) => ({ n: n + 1, from }));
  }, []);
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
    [ask],
  );
  const reopen = useCallback(() => ask(), [ask]);
  return { view, notice, error, lost, reopen };
}
