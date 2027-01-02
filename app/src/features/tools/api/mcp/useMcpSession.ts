/**
 * MCP 연결 하나(화면 메모리). 연결하면 준비(`ready`) 뒤 도구 목록을 한 번 묻고, 요청마다 번호를 붙여 응답을
 * 그 요청에 묶는다. 새 연결·[연결 끊기]·화면 떠남은 이전 연결을 닫고 늦게 온 이벤트를 버린다.
 * 받은 목록과 결과는 화면을 떠나도 남는다.
 */
import { useEffect, useRef, useState } from "react";
import type { McpConnect, McpInput } from "../../../../rpc/gen/rpc";
import { useKept, useKeptRef } from "../../../../workbench/kept";
import { type McpSession, SendFailure, useApiBackend } from "../backend";
import { applyMcp, busy, initialMcp, leaveMcp, type McpState, noteViewCall, type Pending } from "./session";
import { supportsViews, ViewLink } from "./views/link";

type Without<T, K extends keyof T> = T extends unknown ? Omit<T, K> : never;
export type McpRequest = Without<Exclude<McpInput, { type: "cancel" | "view" }>, "id">;

function targetOf(connection: McpConnect) {
  const t = connection.transport;
  if (t.kind === "stdio") return "stdio · " + t.command;
  try {
    const url = new URL(t.url);
    if (url.protocol === "https:" || url.protocol === "http:") return "HTTP · " + url.origin;
  } catch {
    /* A template can be resolved on the daemon. */
  }
  return "HTTP · 연결한 서버";
}
export function useMcpSession() {
  const backend = useApiBackend();
  const [state, setState] = useKept<McpState | null>("mcp.state", null);
  const [left, setLeft] = useKept("mcp.left", false);
  // What was chosen in the catalog belongs to one connection.
  const [connection, setConnection] = useKept("mcp.connection", 0);
  const session = useRef<McpSession | null>(null);
  const generation = useRef(0);
  const seq = useKeptRef("mcp.seq", 0);
  const listed = useRef(false);
  const [target, setTarget] = useState("");
  const [views, present] = useState<ViewLink | null>(null);
  const live = useRef<ViewLink | null>(null);

  useEffect(
    () => () => {
      generation.current += 1;
      live.current?.end();
      live.current = null;
      session.current?.close();
      session.current = null;
      let cut = false;
      setState((st) => {
        const after = st && leaveMcp(st);
        cut = after !== st;
        return after;
      });
      if (cut) setLeft(true);
    },
    [setState, setLeft],
  );

  function write(input: McpInput, reserve: (state: McpState) => McpState | null) {
    const open = session.current;
    if (!open) return;
    let accepted = false;
    // useKept updates the pane's cell synchronously, including consecutive clicks before a render.
    setState((st) => {
      // A delayed action from the previous catalog cannot send to its replacement, even at the same address.
      if (st?.status !== "ready" || !st.server || st.server !== state?.server) return st;
      const next = reserve(st);
      accepted = next !== null;
      return next ?? st;
    });
    if (!accepted || open !== session.current) return;
    try {
      open.send(input);
      return input.id;
    } catch {
      close();
      return undefined;
    }
  }

  function send(input: McpRequest, pending: Pending) {
    const id = `m${++seq.current}`;
    return write({ ...input, id }, (st) =>
      busy(st, pending) ? null : { ...st, pending: { ...st.pending, [id]: pending } },
    );
  }

  function cancel(id: string) {
    write({ type: "cancel", id }, (st) => {
      const target = st.pending[id];
      if (!Object.hasOwn(st.pending, id) || !target || target.cancelling) return null;
      return { ...st, pending: { ...st.pending, [id]: { ...target, cancelling: true } } };
    });
  }

  // 준비되고 스트림이 붙은 뒤 도구 목록을 한 번 묻는다(상태가 바뀔 때마다 보지만 `listed`로 한 번만).
  // biome-ignore lint/correctness/useExhaustiveDependencies: send checks the ready server saved in state and stable refs.
  useEffect(() => {
    if (state?.status !== "ready" || listed.current || !session.current) return;
    listed.current = true;
    send({ type: "list", what: "tools", cursor: null }, { kind: "list", what: "tools" });
  }, [state]);

  function close() {
    generation.current += 1;
    live.current?.end();
    live.current = null;
    present(null);
    session.current?.close();
    session.current = null;
    setLeft(false);
    setState((st) => st && leaveMcp(st));
  }

  async function connect(params: McpConnect) {
    close();
    const gen = generation.current;
    setTarget(targetOf(params));
    listed.current = false;
    setConnection((n) => n + 1);
    setState((st) => initialMcp(st));
    const link = supportsViews()
      ? new ViewLink(
          () => "m" + ++seq.current,
          (input) => {
            if (gen !== generation.current || !session.current) throw new Error("view_session");
            let accepted = false;
            setState((st) => {
              if (!st || st.status !== "ready") return st;
              const next = noteViewCall(st, input);
              accepted = !!next;
              return next ?? st;
            });
            if (!accepted) throw new Error("view_busy");
            try {
              session.current.send(input);
            } catch {
              setState((st) => st && noteViewCall(st, { type: "cancel", id: input.id }));
              throw new Error("view_session");
            }
          },
        )
      : null;
    live.current = link;
    try {
      const opened = await backend.openMcp(params, {
        onEvent: (event) => {
          if (gen !== generation.current) return;
          const consumed = link?.consume(event);
          setState((st) => {
            if (!st) return st;
            if (consumed) {
              if (!("id" in event)) return st;
              const pending = st.pending[event.id];
              if (pending?.kind !== "call" || !pending.view) return st;
              if (event.type === "result") return applyMcp(st, { type: "cancelled", id: event.id });
            }
            return applyMcp(st, event);
          });
        },
        onEnd: () => {
          link?.end();
          if (gen === generation.current) setState((st) => st && applyMcp(st, { type: "closed" }));
        },
      });
      if (gen !== generation.current) return opened.close();
      session.current = opened;
      present(link);
      // 준비 이벤트가 열림보다 먼저 왔을 수 있다: 상태를 다시 그려 목록 요청 효과를 돌린다.
      setState((st) => st && { ...st });
    } catch (error) {
      link?.end();
      if (gen !== generation.current) return;
      const failure =
        error instanceof SendFailure
          ? { code: error.code, detail: error.detail, diagnosticId: error.diagnosticId }
          : { code: "internal" as const };
      setState((st) => ({ ...leaveMcp(st ?? initialMcp()), status: "failed", failure }));
    }
  }

  return { state, left, connection, connect, send, cancel, close, views, target };
}
