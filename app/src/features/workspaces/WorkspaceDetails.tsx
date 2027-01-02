import { useState } from "react";
import type { WorkspaceAction, WorkspaceDelete, WorkspaceStatus } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { openTarget } from "../../workbench/open";
import { useDeleted } from "../agents/history/deleted";
import { visibleTrustText as show } from "../projects/visibleTrustText";
import { resultLabel } from "../runs/runPresentation";
import { eligible, issues, modeLabel, type Row, restored, rows, statusLabel } from "./model";
import { Prepare } from "./Prepare";
import s from "./Workspace.module.css";

function LastCheck({
  projectId,
  task,
  active,
  close,
}: {
  projectId: string;
  task: string;
  active: boolean;
  close(): void;
}) {
  const params = { projectId, agentId: task, limit: 20 };
  const query = useRpcQuery("runtime.runs", params, { refetchOnMount: "always" });
  useTopicInvalidation("runtime.changed", [["runtime.runs", params]], (event) => event.projectId === projectId);
  const run = query.data?.items.find(
    (item) =>
      item.projectId === projectId && item.agentId === task && (item.kind === "agentTest" || item.kind === "task"),
  );
  if (query.error) return <small>검사 기록 확인 불가</small>;
  if (!query.data) return <small>검사 기록 확인 중…</small>;
  return run ? (
    <div className={s.line}>
      <span>
        최근 검사 기록 · {show(run.defId)} · {resultLabel(run)}
      </span>
      <Button
        size="sm"
        disabled={!active}
        onClick={() => {
          if (openTarget({ kind: "run", id: run.id })) close();
        }}
      >
        실행 보기
      </Button>
    </div>
  ) : (
    <small>최근 실행에서 검사 기록을 찾지 못했습니다.</small>
  );
}

function Member({
  row,
  active,
  checked,
  full,
  compare,
  toggle,
  close,
}: {
  row: Row;
  active: boolean;
  checked: boolean;
  full: boolean;
  compare(ids: string[]): void;
  toggle(): void;
  close(): void;
}) {
  const { member, check, name, linked, issue } = row;
  const task = member.task ?? check?.task;
  const title = show(name);
  return (
    <section className={s.card} aria-label={title}>
      <div className={s.line}>
        <h3>
          {title} · {show(member.role)}
        </h3>
        {task ? (
          <strong>{statusLabel(check?.state ?? null)}</strong>
        ) : (
          <label className={s.line}>
            <input
              type="checkbox"
              aria-label={title + " 준비"}
              checked={checked}
              disabled={!active || !eligible(member, check) || (!checked && full)}
              onChange={toggle}
            />
            {issue === "failed" || issue === "rejected" ? "다시 준비" : "준비 대상"}
          </label>
        )}
      </div>
      <small>{show(check?.path ?? member.projectId)}</small>
      <div>
        기준 브랜치 {show(member.baseBranch)} · {check?.baseOid ? <code>{show(check.baseOid)}</code> : "커밋 확인 불가"}
      </div>
      <div>
        도구 프로필 {show(member.profile)} · {modeLabel(member.mode)} · {show(check?.command ?? "프로그램 확인 불가")}
      </div>
      {check && (
        <div>
          준비 명령 {check.setupCount}개 · 복사 설정 {check.copyCount}개
        </div>
      )}
      {issue ? (
        <p className={s.warn}>
          {issues[issue]}
          {issue === "untrusted" &&
            member.mode === "chat" &&
            " 새 에이전트 작업에서 이 폴더의 도구 설정을 별도로 확인하세요."}
        </p>
      ) : (
        !task && (
          <small>
            {eligible(member, check)
              ? "준비 가능 · 실행 승인과 설정은 준비 전에 다시 확인합니다."
              : "준비할 내용을 확인할 수 없습니다."}
          </small>
        )
      )}
      {task && (
        <>
          <div>
            작업 {show(task)}
            {check?.branch && <> · {show(check.branch)}</>}
          </div>
          {check?.workdir && <small>{show(check.workdir)}</small>}
          {linked && (
            <>
              <LastCheck projectId={member.projectId} task={linked} active={active} close={close} />
              <div className={s.line}>
                <Button
                  size="sm"
                  aria-label={title + " 작업 열기"}
                  disabled={!active}
                  onClick={() => {
                    if (!composing() && openTarget({ kind: "agent", id: linked })) close();
                  }}
                >
                  작업 열기
                </Button>
                <Button size="sm" disabled={!active} onClick={() => compare([linked])}>
                  {title} 결과 비교
                </Button>
              </div>
            </>
          )}
          {restored(row) ? (
            <small>복원된 작업입니다. 공간 편집에서 연결을 확정하고 저장한 뒤 연결을 해제할 수 있습니다.</small>
          ) : (
            (check?.state === "closed" || check?.state === "failed") && (
              <small>새 작업을 준비하려면 공간 편집에서 기존 작업 연결을 먼저 해제하세요.</small>
            )
          )}
        </>
      )}
    </section>
  );
}

export function WorkspaceDetails({
  status,
  active,
  edit,
  remove,
  prepare,
  compare,
  close,
}: {
  status: WorkspaceStatus;
  active: boolean;
  edit(): void;
  remove(input: WorkspaceDelete): void;
  prepare(input: WorkspaceAction): void;
  compare(ids: string[]): void;
  close(): void;
}) {
  const [selected, set] = useState<string[]>([]);
  const [action, ask] = useState<"prepare" | "remove">();
  const { name, plan, id, version } = status.workspace;
  const deleted = useDeleted();
  const members = rows(status).map((row) =>
    row.linked && deleted.has(row.linked) ? { ...row, linked: null, check: undefined, issue: "missing" as const } : row,
  );
  const projects = members
    .filter(({ member, check }) => selected.includes(member.projectId) && eligible(member, check))
    .map(({ member }) => member.projectId);
  const tasks = members.flatMap(({ linked }) => (linked ? [linked] : []));
  const canStart = active && projects.length > 0 && projects.length <= 4 && projects.length === selected.length;
  return (
    <div className={s.stack}>
      <div className={s.line}>
        <h2>{show(name)}</h2>
        <small>
          버전 {version} · 프로젝트 {members.length}개
        </small>
        <Button size="sm" disabled={!active} onClick={edit}>
          공간 편집
        </Button>
        <Button size="sm" disabled={!active} onClick={() => ask("remove")}>
          공간 삭제
        </Button>
      </div>
      {plan.length > 0 && (
        <section className={s.plan}>
          <h3>
            공동 계획 · {plan.filter((p) => p.done).length}/{plan.length} 완료
          </h3>
          <ol>
            {plan.map((step, index) => (
              <li key={String(index) + step.text}>
                {step.done ? "완료" : "예정"} · {show(step.text)}
              </li>
            ))}
          </ol>
        </section>
      )}
      <p>작업을 끝내려면 각 작업을 여세요. 연결을 바꾸거나 공간을 삭제해도 작업과 파일은 남습니다.</p>
      <div className={s.line}>
        <Button
          disabled={!canStart}
          variant="primary"
          onClick={() => {
            if (!composing()) ask("prepare");
          }}
        >
          선택한 프로젝트 준비
        </Button>
        <small>선택 {projects.length} / 4</small>
        {tasks.length > 1 && (
          <Button size="sm" disabled={!active} onClick={() => compare(tasks)}>
            연결한 작업 비교
          </Button>
        )}
      </div>
      <div className={s.grid}>
        {members.map((row) => {
          const key = row.member.projectId;
          return (
            <Member
              key={key}
              row={row}
              active={active}
              checked={projects.includes(key)}
              full={projects.length >= 4}
              compare={compare}
              close={close}
              toggle={() =>
                set((prev) =>
                  prev.includes(key) ? prev.filter((id) => id !== key) : prev.length < 4 ? [...prev, key] : prev,
                )
              }
            />
          );
        })}
      </div>
      {action === "prepare" && (
        <Prepare
          status={status}
          projects={projects}
          enabled={canStart}
          close={() => ask(undefined)}
          submit={(action) => {
            ask(undefined);
            set([]);
            prepare(action);
          }}
        />
      )}
      {action === "remove" && (
        <Dialog
          open
          title="공동 작업 공간 삭제"
          onOpenChange={(open) => {
            if (!open) ask(undefined);
          }}
          footer={
            <>
              <Button onClick={() => ask(undefined)}>취소</Button>
              <Button
                variant="danger"
                disabled={!active}
                onClick={() => {
                  if (active && !composing()) {
                    ask(undefined);
                    remove({ id, expect: version });
                  }
                }}
              >
                공간만 삭제
              </Button>
            </>
          }
        >
          <div className={s.stack}>
            <strong>
              {show(name)} · 프로젝트 {members.length}개 · 계획 {plan.length}개
            </strong>
            <p>공간과 계획, 연결을 삭제합니다. 작업과 브랜치, 작업 폴더는 그대로 남습니다.</p>
            {members.map(({ name, member, check }) => (
              <div key={member.projectId}>
                {show(name)} · {show(member.task ?? check?.task ?? "연결된 작업 없음")}
                {check?.workdir && <> · {show(check.workdir)}</>}
              </div>
            ))}
          </div>
        </Dialog>
      )}
    </div>
  );
}
