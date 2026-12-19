import { useEffect, useMemo, useState } from "react";
import type { ClientStream } from "../../rpc/client-streams";
import type { LogFilter, LogLine, LogSource, OpenLogs } from "../../rpc/gen/rpc";
import { useRpcSession } from "../../rpc/RpcProvider";
import { LiveLogBuffer } from "./model";

interface LogSnapshot {
  lines: LogLine[];
  error: string | null;
  ended: boolean;
}
const empty: LogSnapshot = { lines: [], error: null, ended: false };

export function useLogLines(sources: LogSource[], filter: LogFilter, retry: number) {
  const { client, state, generation } = useRpcSession();
  // React can batch a reconnect into one ready-to-ready render. A new
  // Welcome replaces the transport even when the daemon generation is unchanged.
  const { welcomeCount } = client;
  // A short run may finish before this view opens. Read its retained history,
  // then follow the same stream; file/container-only selections remain live tails.
  const from = sources.some((source) => source.kind === "run") ? { offset: 0 } : "tail";
  const key = JSON.stringify({ sources, from, filter } satisfies OpenLogs);
  // Hide the old rows on the very render that changes the subscription, before effect cleanup.
  const request = useMemo(
    () => ({ client, state, generation, welcomeCount, key, retry }),
    [client, state, generation, welcomeCount, key, retry],
  );
  const [snapshot, setSnapshot] = useState<{ request: typeof request; view: LogSnapshot }>();
  useEffect(() => {
    const params: OpenLogs = JSON.parse(request.key);
    setSnapshot(undefined);
    if (request.state !== "ready" || params.sources.length === 0) return;
    let disposed = false;
    let ended = false;
    let shown = false;
    let timer: number | undefined;
    let stream: ClientStream | undefined;
    const live = new LiveLogBuffer();
    const publish = (error: string | null = null) => {
      shown = true;
      setSnapshot({ request, view: { lines: live.snapshot(), error, ended } });
    };
    const finish = (error: string | null = null) => {
      ended = true;
      window.clearTimeout(timer);
      publish(error);
    };
    const close = () => {
      stream?.end();
      stream = undefined;
    };
    void request.client
      .openStream("logs.open", params, {
        onData(bytes, ack) {
          try {
            if (disposed || ended || !live.push(bytes)) return;
            // No animation frame is required in a background window. New rows
            // never postpone an already scheduled update or hold stream credit.
            if (!shown) publish();
            else if (timer === undefined) {
              timer = window.setTimeout(() => {
                timer = undefined;
                if (!disposed && !ended) publish();
              }, 16);
            }
          } catch {
            finish("로그를 읽지 못했습니다. 다시 연결해 주세요.");
          } finally {
            ack();
          }
          if (ended) close();
        },
        onEnd() {
          if (disposed || ended) return;
          try {
            live.finish();
            finish();
          } catch {
            finish("로그 줄을 끝까지 받지 못했습니다.");
          }
        },
      })
      .then((opened) => {
        if (disposed || ended) opened.end();
        else stream = opened;
      })
      .catch(() => {
        if (!disposed) finish("로그를 열지 못했습니다. 소스와 필터를 확인해 주세요.");
      });
    return () => {
      disposed = true;
      window.clearTimeout(timer);
      close();
    };
  }, [request]);
  return { ...(snapshot?.request === request ? snapshot.view : empty), connected: state === "ready" };
}
