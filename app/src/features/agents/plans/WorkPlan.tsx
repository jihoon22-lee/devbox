import { useRef, useState } from "react";
import type { AnchorKind, EditPlan, PlanSource } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog, useToasts } from "../../../ui";
import { useList } from "../chat/listHandle";
import { shown } from "../chat/unseen";
import { PlanChanges, problem, StepEditor, StepList } from "./PlanSteps";
import s from "./WorkPlan.module.css";

const kindLabel: Record<AnchorKind, string> = {
  user: "지시",
  answer: "답변",
  plan: "계획",
  files: "변경",
  request: "요청",
};

function useDestination(close: () => void) {
  const list = useList();
  const target = useRef<number | null>(null);
  return {
    go(position: number) {
      target.current = position;
      close();
    },
    restore() {
      const position = target.current;
      if (position === null) return;
      target.current = null;
      // Jump through the same Feed as an in-conversation link. It retains
      // the reading position and decides which continuation to request.
      // Let Dialog restore the invoking button first. If the position is
      // gone it stays focused. Jump only takes focus when it is unchanged.
      queueMicrotask(
        () =>
          void list.jump(position, "box").then((ok) => {
            if (!ok) useToasts.getState().push({ tone: "warn", title: "대화에서 이 위치를 찾지 못했습니다." });
          }),
      );
    },
  };
}

export function OutlineButton({ id }: { id: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        대화 목차
      </Button>
      {open && <OutlineDialog id={id} close={() => setOpen(false)} />}
    </>
  );
}

function OutlineDialog({ id, close }: { id: string; close: () => void }) {
  const [pages, setPages] = useState<number[]>([]);
  const before = pages.at(-1) ?? null;
  const jump = useDestination(close);
  const query = useRpcQuery("agents.outline", { id, before }, { staleTime: 0, refetchOnMount: "always" });
  const page = query.data;
  const { state } = useRpcSession();
  return (
    <Dialog
      open
      title="대화 목차"
      width={620}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      onCloseAutoFocus={jump.restore}
      footer={
        <>
          <Button
            disabled={!page?.before || query.isFetching || state !== "ready"}
            onClick={() => {
              if (page?.before) setPages([...pages, page.before]);
            }}
          >
            앞쪽 목차
          </Button>
          <Button disabled={!pages.length || query.isFetching} onClick={() => setPages(pages.slice(0, -1))}>
            뒤쪽 목차
          </Button>
          <Button onClick={close}>닫기</Button>
        </>
      }
    >
      <div className={s.row}>
        <span>최근 항목부터 표시합니다.</span>
        <Button
          size="sm"
          disabled={query.isFetching || state !== "ready"}
          onClick={() => (pages.length ? setPages([]) : void query.refetch())}
        >
          최신 목차
        </Button>
      </div>
      {state !== "ready" && <p role="status">다시 연결한 뒤 이동하세요.</p>}
      {query.error && (
        <p role="alert">
          목차를 읽지 못했습니다. <Button onClick={() => void query.refetch()}>다시 읽기</Button>
        </p>
      )}
      {query.isFetching && <p role="status">목차를 읽는 중…</p>}
      {page && !page.rows.length && <p>목차에 표시할 지시나 답변이 없습니다.</p>}
      <ol className={s.list}>
        {page?.rows.map((row) => (
          <li key={row.position}>
            <button
              type="button"
              className={s.link}
              onClick={() => jump.go(row.position)}
              disabled={state !== "ready" || query.isFetching || !!query.error}
            >
              <span>{kindLabel[row.kind]}</span>
              <span>{row.label ? shown(row.label) : `대화 ${row.position}번`}</span>
              {row.atMs != null && <time>{new Date(row.atMs).toLocaleString("ko")}</time>}
            </button>
          </li>
        ))}
      </ol>
    </Dialog>
  );
}

type PlanProps = { id: string; closed: boolean; conversation?: boolean };
export function PlanButton(props: PlanProps) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        진행 계획
      </Button>
      {open && <PlanDialog {...props} close={() => setOpen(false)} />}
    </>
  );
}

function PlanDialog({ id, closed, conversation, close }: PlanProps & { close: () => void }) {
  const [source, setSource] = useState<PlanSource>(conversation ? "tool" : "user");
  const [version, setVersion] = useState<number | null>(null);
  const [draft, change] = useState<EditPlan>();
  const [diff, setDiff] = useState(false);
  const jump = useDestination(close);
  const { state } = useRpcSession();
  const params = { id, source, version };
  const query = useRpcQuery("agents.plan", params, {
    staleTime: 0,
    refetchOnMount: "always",
    refetchOnWindowFocus: "always",
  });
  const save = useRpcMutation("agents.set_plan");
  const item = query.data?.plan;
  useTopicInvalidation(
    "agents.changed",
    [["agents.plan", params]],
    (event) => event.id === id && source === "user" && !version,
  );
  useTopicInvalidation(
    "agents.timeline_changed",
    [["agents.plan", params]],
    (event) => event.id === id && source === "tool" && !version && !event.live.length,
  );
  const conflict = !!draft && (query.data?.latest !== draft.version || save.error?.code === "agents.list_changed");
  const blocked = state !== "ready" || query.isFetching || !!query.error || save.isPending;
  const view = (source: PlanSource, version: number | null = null) => {
    setSource(source);
    setVersion(version);
    setDiff(false);
  };
  const refresh = () => {
    change(undefined);
    save.reset();
    if (state === "ready") void query.refetch();
  };
  const submit = () => {
    if (blocked || closed || !draft || conflict || problem(draft.steps)) return;
    save.mutate(draft, { onSuccess: refresh });
  };
  return (
    <Dialog
      open
      title="진행 계획"
      width={640}
      onOpenChange={(open) => {
        if (!open && !draft) close();
      }}
      onCloseAutoFocus={jump.restore}
      footer={
        draft ? (
          <>
            <Button disabled={save.isPending} onClick={refresh}>
              편집 취소
            </Button>
            <Button
              disabled={blocked || closed || conflict || !!problem(draft.steps)}
              onClick={submit}
              variant="primary"
            >
              계획 저장
            </Button>
          </>
        ) : (
          <Button onClick={close}>닫기</Button>
        )
      }
    >
      <div className={s.row}>
        <Button disabled={!!draft} aria-pressed={source === "tool"} onClick={() => view("tool")}>
          도구 계획
        </Button>
        <Button disabled={!!draft} aria-pressed={source === "user"} onClick={() => view("user")}>
          내 계획
        </Button>
      </div>
      <p>진행 계획을 바꿔도 완료 조건이나 에이전트 지시는 바뀌지 않습니다.</p>
      {state !== "ready" && <p role="status">연결이 끊겼습니다. 다시 연결한 뒤 저장하세요.</p>}
      {query.isFetching && <p role="status">계획을 읽는 중…</p>}
      {query.error && (
        <p role="alert">
          계획을 읽지 못했습니다. <Button onClick={() => void query.refetch()}>다시 읽기</Button>
        </p>
      )}
      {conflict ? (
        <p role="alert">다른 창에서 계획을 변경했습니다. 편집 내용을 복사한 뒤 최신 계획을 확인하세요.</p>
      ) : (
        save.error && <p role="alert">저장 결과를 확인하지 못했습니다. 편집 내용을 보존했습니다.</p>
      )}
      {draft ? (
        <StepEditor steps={draft.steps} change={(steps) => change({ ...draft, steps })} disabled={save.isPending} />
      ) : (
        item && (
          <>
            {item.version > 0 && (
              <div className={s.row}>
                <span>
                  버전 {item.version} · {new Date(item.atMs).toLocaleString("ko")}
                </span>
                <Button size="sm" disabled={item.version <= 1} onClick={() => view(source, item.version - 1)}>
                  이전 버전
                </Button>
                {version !== null && (
                  <Button size="sm" onClick={() => view(source)}>
                    최신 버전
                  </Button>
                )}
                {item.version > 1 && (
                  <Button size="sm" aria-expanded={diff} onClick={() => setDiff(!diff)}>
                    변경 내역
                  </Button>
                )}
                {conversation && version === null && item.position != null && (
                  <Button
                    size="sm"
                    disabled={blocked}
                    onClick={() => {
                      if (item.position != null) jump.go(item.position);
                    }}
                  >
                    대화에서 보기
                  </Button>
                )}
              </div>
            )}
            {diff && item.version > 1 && <PlanChanges plan={item} />}
            {source === "tool" && item.version > 0 && !item.steps.length ? (
              <p>도구가 계획의 모든 단계를 지웠습니다.</p>
            ) : (
              <StepList steps={item.steps} />
            )}
            {source === "tool" && !item.version && (
              <p>도구가 단계별 정보를 제공하지 않으면 대화에서 원래 답변을 확인하세요.</p>
            )}
            {source === "user" && !closed && version === null && (
              <Button
                size="sm"
                disabled={blocked}
                onClick={() => change({ id, version: item.version, steps: item.steps })}
              >
                계획 편집
              </Button>
            )}
          </>
        )
      )}
    </Dialog>
  );
}
