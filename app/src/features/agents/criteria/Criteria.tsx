import { useState } from "react";
import type { CriterionStatus, CriterionView, TaskCriteria } from "../../../rpc/gen/rpc";
import { useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { mainWindow } from "../../../shell/mainWindow";
import { openMain } from "../../../shell/openMain";
import { Button, Dialog } from "../../../ui";
import { openTarget } from "../../../workbench/open";
import s from "./Criteria.module.css";
import { CriteriaFields } from "./Fields";
import { criteriaProblem, sources } from "./model";

const statuses: Record<CriterionStatus, string> = {
  passed: "충족",
  failed: "실패",
  pending: "대기 중",
  changedDuring: "검사 중 변경됨",
  changedAfter: "검사 후 변경됨",
  unknown: "확인 불가",
};

type Props = { id: string; closed: boolean; projectId?: string };

function Evidence({ row, close }: { row: CriterionView; close: () => void }) {
  const { source, status, runId, resultMs, resultMark } = row;
  return (
    <li className={s.row}>
      <strong>{row.label}</strong>
      <div className={s.line}>
        <span>
          {sources[source.kind]} · {statuses[status]}
        </span>
        {source.kind === "check" && <span className={s.facts}>{source.definition}</span>}
        {runId && (
          <Button
            size="sm"
            onClick={() => {
              if (mainWindow()) {
                if (openTarget({ kind: "run", id: runId })) close();
              } else openMain({ run: runId });
            }}
          >
            실행 {runId} 열기
          </Button>
        )}
        {source.kind === "result" && (
          <Button
            size="sm"
            onClick={() => {
              if (mainWindow()) {
                if (openTarget({ kind: "agent", id: source.task })) close();
              } else openMain({ agent: source.task });
            }}
          >
            작업 {source.task} 열기
          </Button>
        )}
      </div>
      {resultMark && resultMs !== null && (
        <span className={s.facts}>
          결과 {resultMark} · {new Date(resultMs).toLocaleString("ko-KR")}
        </span>
      )}
    </li>
  );
}

function CriteriaDialog({ id, closed, projectId, close }: Props & { close: () => void }) {
  const [draft, edit] = useState<TaskCriteria>();
  const connected = useRpcSession().state === "ready";
  const query = useRpcQuery("agents.criteria", { id }, { refetchOnMount: "always", refetchOnWindowFocus: "always" });
  const view = query.data;
  const keys = [["agents.criteria", { id }]];
  const historical = closed || view?.closedMs != null;
  const offline = !connected && view?.closedMs == null;
  useTopicInvalidation(
    "agents.changed",
    keys,
    (event) =>
      event.id === id ||
      (!historical && !!view?.items.some(({ source }) => source.kind === "result" && source.task === event.id)),
  );
  useTopicInvalidation(
    "runtime.changed",
    keys,
    (event) =>
      !historical && event.projectId === projectId && !!view?.items.some(({ source }) => source.kind === "check"),
  );
  const save = useRpcMutation("agents.set_criteria");
  const changed = draft && (draft.version !== view?.version || save.error?.code === "agents.list_changed");
  const refresh = () => {
    save.reset();
    edit(undefined);
    if (connected) void query.refetch();
  };
  const submit = () => {
    if (!draft || !connected || changed || historical || save.isPending || criteriaProblem(draft.items)) return;
    save.mutate(draft, { onSuccess: refresh });
  };
  const complete = view?.items.filter((item) => item.status === "passed").length;
  return (
    <Dialog
      open
      title="완료 조건"
      width={560}
      onOpenChange={(open) => {
        if (!open && !save.isPending && !draft) close();
      }}
      footer={
        draft ? (
          <>
            <Button disabled={save.isPending} onClick={refresh}>
              편집 취소
            </Button>
            <Button
              variant="primary"
              disabled={!connected || save.isPending || !!changed || historical || !!criteriaProblem(draft.items)}
              onClick={submit}
            >
              조건 저장
            </Button>
          </>
        ) : (
          <>
            <Button onClick={close}>닫기</Button>
            <Button disabled={!connected || query.isFetching} onClick={refresh}>
              다시 확인
            </Button>
            {view && connected && !historical && !query.error && !query.isFetching && (
              <Button
                variant="primary"
                onClick={() =>
                  edit({
                    id,
                    version: view.version,
                    items: view.items.map(({ label, source }) => ({ label, source })),
                  })
                }
              >
                조건 편집
              </Button>
            )}
          </>
        )
      }
    >
      {draft ? (
        <>
          <CriteriaFields
            items={draft.items}
            onChange={(items) => edit({ ...draft, items })}
            disabled={!connected || save.isPending || historical}
          />
          {offline ? (
            <p role="status">연결 후 다시 확인</p>
          ) : historical ? (
            <p role="alert">작업이 닫혀 조건을 저장할 수 없습니다.</p>
          ) : changed ? (
            <p role="alert">다른 창에서 조건을 바꿨습니다. 편집을 취소하면 최신 조건을 확인할 수 있습니다.</p>
          ) : (
            save.error && <p role="alert">완료 조건을 저장하지 못했습니다. 입력한 내용은 이 창에 남아 있습니다.</p>
          )}
        </>
      ) : offline ? (
        <p role="status">연결 후 다시 확인</p>
      ) : query.error ? (
        <p role="alert">완료 조건을 불러오지 못했습니다.</p>
      ) : !view || query.isFetching ? (
        <p role="status">완료 조건을 확인하는 중…</p>
      ) : (
        <>
          {view.closedMs !== null && (
            <p>닫을 때 기록한 조건입니다. 당시 다시 검사할 수 없던 항목은 확인 불가로 남습니다.</p>
          )}
          {view.items.length === 0 ? (
            <p>등록한 완료 조건이 없습니다.</p>
          ) : (
            <>
              <p>
                전체 {view.items.length}개 중 {complete}개 충족
              </p>
              <ol className={s.list}>
                {view.items.map((row, i) => (
                  <Evidence key={i} row={row} close={close} />
                ))}
              </ol>
            </>
          )}
        </>
      )}
    </Dialog>
  );
}

/** Worktree checks run only when this view is opened or refreshed. */
export function CriteriaButton(props: Props) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        완료 조건
      </Button>
      {open && <CriteriaDialog key={props.id} {...props} close={() => setOpen(false)} />}
    </>
  );
}
