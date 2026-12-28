import { hashKey } from "@tanstack/react-query";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { type RpcClient, RpcError } from "../../rpc/client";
import type { MutationIntent } from "../../rpc/query";
import { useRpc, useRpcSession } from "../../rpc/RpcProvider";
import { readTerminalList } from "../../rpc/terminalPages";
import { Button, ConfirmDialog } from "../../ui";
import { type NewSession, type Session, useCreateSession } from "./useSessions";

// A different folder, or closing and reopening the bottom panel, cannot settle a lost press.
const clients = new WeakMap<RpcClient, { unresolved: Map<string, MutationIntent>; pending: Set<string> }>();
type Connection = { welcome: number; daemon: string | undefined };

/** Changing the owning task or project folder dismisses its prompt, even if a lookup is still in flight. */
export function useCreateRecovery({ scope, bottom = false }: { scope?: string; bottom?: boolean } = {}) {
  const client = useRpc();
  const retained = useRef<MutationIntent | null>(null);
  const send = useCreateSession(retained);
  const [question, setQuestion] = useState<{ params: NewSession; id: string }>();
  const answer = useRef<(connection?: Connection) => void>(undefined);
  const active = useRef(false);
  const owner = useRef<{ scope?: string }>(undefined);
  useLayoutEffect(() => {
    owner.current = { scope };
    setQuestion(undefined);
    return () => {
      owner.current = undefined;
      answer.current?.();
      answer.current = undefined;
    };
  }, [scope]);
  const choose = (connection?: Connection) => {
    answer.current?.(connection);
    answer.current = undefined;
    setQuestion(undefined);
  };
  const create = async (input: NewSession) => {
    // One hook has one receipt slot and one dialog. A remount must also wait for the
    // same folder's pending result before it can decide whether to look it up.
    const caller = owner.current;
    const params = { ...input };
    const key = hashKey([params]);
    const requests = clients.get(client) ?? {
      unresolved: new Map<string, MutationIntent>(),
      pending: new Set<string>(),
    };
    const { unresolved, pending } = requests;
    if (!caller || caller.scope !== scope || active.current || pending.has(key)) throw new RpcError("cancelled");
    clients.set(client, requests);
    pending.add(key);
    active.current = true;
    try {
      retained.current = unresolved.get(key) ?? null;
      for (;;) {
        const lookup = retained.current;
        try {
          const session = await send(params);
          unresolved.delete(key);
          return session;
        } catch (error) {
          const missing = error instanceof RpcError && (error.code === "result_unknown" || error.code === "internal");
          // An internal failure can itself be the cached result. Another lookup
          // would repeat it until expiry without helping the user find the shell.
          const intent = retained.current ?? (missing ? lookup : null);
          // Cancelling or refusing a lookup says nothing about the original write.
          if (intent?.ambiguous) unresolved.set(key, intent);
          else if (!lookup || (error instanceof RpcError && error.code.startsWith("terminal."))) unresolved.delete(key);
          if (owner.current !== caller || !intent?.ambiguous || !missing) throw error;
          const choice = await new Promise<Connection | undefined>((resolve) => {
            answer.current = resolve;
            setQuestion({ params, id: intent.attempt.requestId });
          });
          if (
            !choice ||
            owner.current !== caller ||
            client.state !== "ready" ||
            client.welcomeCount !== choice.welcome ||
            client.daemonId !== choice.daemon ||
            unresolved.get(key) !== intent
          )
            throw error;
          retained.current = null;
        }
      }
    } finally {
      active.current = false;
      pending.delete(key);
    }
  };
  return {
    create,
    uncertain: (params: NewSession) => clients.get(client)?.unresolved.has(hashKey([params])),
    dialog: question && <CreateRecovery key={question.id} params={question.params} bottom={bottom} choose={choose} />,
  };
}

function CreateRecovery({
  params,
  bottom,
  choose,
}: {
  params: NewSession;
  bottom: boolean;
  choose(connection?: Connection): void;
}) {
  const { client, state } = useRpcSession();
  const welcome = client.welcomeCount;
  const daemon = client.daemonId;
  const [retry, setRetry] = useState(0);
  const [answer, setAnswer] = useState<Connection & { retry: number; items?: Session[] }>();
  useEffect(() => {
    if (state !== "ready") return;
    const abort = new AbortController();
    const limit = setTimeout(() => {
      abort.abort();
      setAnswer({ welcome, daemon, retry });
    }, 5000);
    const finish = (items?: Session[]) => {
      clearTimeout(limit);
      if (!abort.signal.aborted) setAnswer({ welcome, daemon, retry, items });
    };
    // A cached list or a read already in progress can predate the failed creation.
    queueMicrotask(() => {
      if (abort.signal.aborted) return;
      void readTerminalList(client, { projectId: null }, abort.signal).then(
        (list) => finish(list.items.filter((item) => item.kind === "shell")),
        () => finish(),
      );
    });
    return () => {
      clearTimeout(limit);
      abort.abort();
    };
  }, [client, state, welcome, daemon, retry]);
  const checked =
    state === "ready" && answer?.welcome === welcome && answer.daemon === daemon && answer.retry === retry
      ? answer
      : undefined;
  const target = params.attachZellij
    ? `zellij · ${params.attachZellij}`
    : [params.cwd ?? (params.projectId ? "프로젝트 폴더" : "홈"), params.command].filter(Boolean).join(" · ");
  return (
    <ConfirmDialog
      open
      title={bottom ? "하단 터미널 열기 결과 확인" : "터미널 열기 결과 확인"}
      body="이전 요청의 결과를 확인하지 못했습니다. 이미 터미널이 열렸다면 중복으로 실행될 수 있습니다. 목록을 확인한 뒤 새로 열지 선택해 주세요."
      confirmLabel="새 요청으로 열기"
      tone="primary"
      disabled={!checked?.items}
      onConfirm={() => checked?.items && choose(checked)}
      onCancel={() => choose()}
    >
      <div style={{ overflowWrap: "anywhere" }}>
        <p>
          요청한 터미널 · {params.projectId ?? "미연결"} ·{" "}
          <bdi dir="ltr" style={{ whiteSpace: "pre-wrap" }}>
            {target}
          </bdi>
        </p>
        {state !== "ready" ? (
          <p role="status">다시 연결되면 터미널 목록을 확인합니다.</p>
        ) : !checked ? (
          <p role="status">터미널 목록을 확인하고 있습니다.</p>
        ) : !checked.items ? (
          <>
            <p role="alert">터미널 목록을 불러오지 못했습니다.</p>
            <Button onClick={() => setRetry((value) => value + 1)}>목록 다시 확인</Button>
          </>
        ) : !checked.items.length ? (
          <p role="status">목록에 셸이 없습니다.</p>
        ) : (
          <ul aria-label="현재 터미널">
            {checked.items.map((item) => (
              <li key={item.id}>
                {item.alive ? "실행 중" : "종료됨"} · {item.title} · {new Date(item.createdMs).toLocaleString("ko-KR")}
                <br />
                {item.projectId ?? "미연결"} · <bdi dir="ltr">{item.cwd}</bdi> · {item.command}
              </li>
            ))}
          </ul>
        )}
      </div>
    </ConfirmDialog>
  );
}
