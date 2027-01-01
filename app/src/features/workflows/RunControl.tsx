import type { WorkflowRun } from "../../rpc/gen/rpc";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { useDeleted } from "../agents/history/deleted";
import { ownerProject } from "../agents/model";
import { visibleTrustNote } from "../projects/visibleTrustText";
import { kinds } from "./graph";
import { sharingNote, show, stateLabels, stepName } from "./model";
import { reviewedInstruction, StepSummary } from "./Review";
import s from "./Workflow.module.css";

export type Control = { kind: "pause" | "resume" | "cancel" } | { kind: "confirm"; step: string; approve: boolean };

const titles = {
  pause: "워크플로 멈추기",
  resume: "워크플로 계속",
  cancel: "이번 실행 취소",
};

const consequences = {
  pause: "다음 단계를 진행하지 않습니다. 이미 접수된 작업과 실행은 계속될 수 있습니다.",
  resume: "저장된 진행 상황에서 이어 갑니다. 접수된 작업을 다시 보내지 않습니다.",
  cancel:
    "기다리는 단계를 건너뛰고 이번 실행을 취소합니다. 되돌릴 수 없습니다. 이미 접수된 작업과 실행, 폴더는 그대로 남습니다.",
};

export function RunControl({
  run,
  hold,
  choice,
  ready,
  back,
  accept,
}: {
  run: WorkflowRun;
  hold?: boolean;
  choice: Control;
  ready: boolean;
  back(): void;
  accept(): void;
}) {
  const decision = choice.kind === "confirm" ? choice : undefined;
  const index = run.steps.findIndex((p) => p.step === decision?.step);
  const current = run.definition.steps[index];
  const a = current?.action;
  const from = a?.type === "check" && a.agentStep;
  const origin = from ? run.steps.find((p) => p.step === from && p.state === "success")?.task : undefined;
  const query = useRpcQuery("agents.get", { id: origin ?? "" }, { enabled: !!origin, refetchOnMount: "always" });
  useTopicInvalidation("agents.changed", [["agents.get", { id: origin ?? "" }]], (p) => p.id === origin);
  const deleted = useDeleted();
  const task = query.data;
  const found =
    !!task &&
    task.id === origin &&
    a?.type === "check" &&
    ownerProject(task) === a.projectId &&
    !deleted.has(task.id) &&
    task.state !== "closed" &&
    !query.isError &&
    !query.isFetching;
  const missing = !!from && !found;
  const unavailable =
    decision?.approve &&
    current &&
    (missing ||
      (a?.type === "followUp" && deleted.has(a.task)) ||
      ("instruction" in current.action && !reviewedInstruction(current, run)));
  const title = choice.kind !== "confirm" ? titles[choice.kind] : choice.approve ? "이 단계 승인" : "이 단계 거절";
  const enabled =
    ready &&
    !unavailable &&
    (!decision || (current && run.steps[index]?.state === "awaiting" && run.state === "active"));
  return (
    <Dialog
      open
      title={title}
      width={740}
      onOpenChange={(open) => {
        if (!open && !composing()) back();
      }}
      footer={
        <>
          <Button onClick={back}>돌아가기</Button>
          <Button
            variant={choice.kind === "cancel" || decision?.approve === false ? "danger" : "primary"}
            disabled={!enabled}
            onClick={() => {
              if (!composing() && enabled) accept();
            }}
          >
            {title}
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <h2>
          {show(run.definition.name)} · 버전 {run.definition.version}
        </h2>
        <small>
          실행 ID · {show(run.id)} · {stateLabels[run.state]}
        </small>
        {choice.kind !== "confirm" ? (
          <p>{consequences[choice.kind]}</p>
        ) : (
          current && (
            <>
              <section className={s.card}>
                <h3>
                  {stepName(run.definition.steps, current.id)} · {kinds[current.action.type]}
                </h3>
                <StepSummary definition={run.definition} step={current} binding={run.bindings[index]} run={run} />
                {from && found && task && (
                  <p className={s.text}>
                    실제 검사 폴더 · {show(task.workdir)}
                    {task.branch && " · " + show(task.branch)}
                  </p>
                )}
                {from && missing && (
                  <small>{query.isFetching ? "검사 폴더 확인 중…" : "검사할 작업과 폴더를 확인하지 못했습니다."}</small>
                )}
              </section>
              {choice.approve ? (
                <p>
                  {a?.type === "confirm"
                    ? "이 질문에 예로 답합니다. 성공 조건을 충족한 단계가 이어집니다."
                    : a?.type === "check"
                      ? "이 단계의 검사 한 건과 등록된 선행 실행을 허용합니다."
                      : a?.type === "followUp"
                        ? "표시한 지시 한 건을 기존 대화에 예약합니다. 대화 초안은 그대로 둡니다."
                        : "이 단계에서 새 작업 하나를 만들고 표시한 지시를 보냅니다."}
                </p>
              ) : (
                <p>이 단계를 거절하면 실패로 기록됩니다. 실패 조건을 기다리던 단계가 이어질 수 있습니다.</p>
              )}
              {a && "share" in a && !!a.share.length && <small>{sharingNote}</small>}
              <small>{visibleTrustNote}</small>
            </>
          )
        )}
        {hold && (
          <p className={s.notice}>
            직접 처리하면 이 실행에 남아 있는 자동 실행 허용이 모두 중단됩니다. 다시 켜지지 않습니다.
          </p>
        )}
        {!ready && <p role="alert">실행 상태를 다시 확인하세요.</p>}
        {unavailable && !query.isFetching && (
          <p role="alert">실제 대상이나 전달할 내용을 확인하지 못했습니다. 승인할 수 없습니다.</p>
        )}
      </div>
    </Dialog>
  );
}
