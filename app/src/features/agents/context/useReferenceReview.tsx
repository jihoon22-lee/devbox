import { useEffect, useRef, useState } from "react";
import type { RpcClient } from "../../../rpc/client";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog, useToasts } from "../../../ui";
import { composing } from "../../../workbench/input";
import { shown } from "../chat/unseen";
import { INPUT_BYTES } from "../limits";
import { claudeFiles } from "../quotes/quote";
import s from "./Context.module.css";
import { Preview } from "./material";
import { bytes, type ContextRequest, parseContext } from "./model";
import { type ReviewedSource, reviewSources } from "./sources";

export type Receiver = {
  tool: string;
  permission: string;
  place: string;
  projectId?: string | null;
  projectName?: string;
  model?: string;
};
interface Request {
  context: ContextRequest;
  text: string;
  target: Receiver;
  draft?: boolean;
}
interface Pending extends Request {
  rows: ReviewedSource[];
  finish: (accepted: boolean) => void;
}
export function Destination({ target }: { target: Receiver }) {
  return (
    <div className={s.stack}>
      <strong>
        받는 도구 · {shown(target.tool)}
        {target.model && ` · ${shown(target.model)}`}
      </strong>
      <span>
        작업 대상 · {shown(target.projectName ?? target.projectId ?? "프로젝트 미연결")} · {shown(target.place)}
      </span>
      <span>권한 · {shown(target.permission)}</span>
    </div>
  );
}
async function confirmedRows(client: RpcClient, request: Request, signal: AbortSignal) {
  if (!parseContext(request.context) || bytes(request.text) > INPUT_BYTES) throw new Error("size");
  const rows = await reviewSources(client, request.context.sources, signal);
  if (rows.some((row) => row.redacted)) throw new Error("new secret");
  const safe = await client.call("secrets.mask", { text: request.text }, { signal });
  if (safe.text !== request.text || safe.count > 0) throw new Error("redacted");
  return rows;
}

// Scope approval to the visible destination, payload, revision and connection.
// The existing start or draft lock is still required after this returns.
export function useReferenceReview() {
  const { client, state } = useRpcSession();
  const [review, setReview] = useState<Pending>();
  const active = useRef<{ abort: AbortController; cancel?: () => void } | undefined>(undefined);
  useEffect(
    () => () => {
      active.current?.abort.abort();
      active.current?.cancel?.();
      active.current = undefined;
    },
    [],
  );
  const check = async (request: Request) => {
    if (active.current || state !== "ready" || composing()) return false;
    const connection = client.welcomeCount;
    const abort = new AbortController();
    active.current = { abort };
    const unchanged = () => !abort.signal.aborted && client.state === "ready" && client.welcomeCount === connection;
    const refuse = (title: string) => {
      if (!abort.signal.aborted) useToasts.getState().push({ tone: "warn", title });
      return false;
    };
    try {
      if (bytes(request.text) > INPUT_BYTES) return refuse("지시와 자료를 합해 64 KiB 이내로 줄이세요.");
      const rows = await confirmedRows(client, request, abort.signal);
      if (!unchanged()) return false;
      const agreed = await new Promise<boolean>((finish) => {
        active.current = { abort, cancel: () => finish(false) };
        setReview({ ...request, rows, finish });
      });
      if (!abort.signal.aborted) setReview(undefined);
      if (!agreed || !unchanged()) return false;
      const latest = await confirmedRows(client, request, abort.signal);
      if (JSON.stringify(rows) !== JSON.stringify(latest))
        return refuse("확인 중 자료가 바뀌었습니다. 받는 작업과 내용을 다시 확인하세요.");
      return unchanged();
    } catch {
      return refuse("자료와 가린 내용을 확인하지 못했습니다. 비밀 저장소와 원본을 확인하고 자료를 다시 선택하세요.");
    } finally {
      active.current = undefined;
    }
  };
  const dialog = review && (
    <Dialog
      open
      width={620}
      title={review.draft ? "지시에 자료 추가" : "참고 자료 전송 확인"}
      onOpenChange={(open) => {
        if (!open) review.finish(false);
      }}
      footer={
        <>
          <Button onClick={() => review.finish(false)}>취소</Button>
          <Button
            variant="primary"
            disabled={state !== "ready"}
            onClick={() => {
              if (!composing()) review.finish(true);
            }}
          >
            {review.draft ? "초안 끝에 추가" : "이 내용으로 시작"}
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <Destination target={review.target} />
        {review.context.kind === "side" && (
          <p>별도 작업에서 질문합니다. 읽기만 해 달라는 지시를 넣습니다. 실제 도구 권한은 위 설정을 따릅니다.</p>
        )}
        {review.draft && <p>기존 초안은 유지됩니다. 추가한 글은 직접 전송하세요.</p>}
        <Preview rows={review.rows} projectId={review.target.projectId} text={review.text} />
        {claudeFiles(review.text) && <p role="alert">{claudeFiles(review.text)}</p>}
      </div>
    </Dialog>
  );
  return { check, dialog };
}
