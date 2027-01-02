import { useState } from "react";
import type { WorkflowRun } from "../../rpc/gen/rpc";
import { EditorDialog, useEditorDraft } from "../../shell/editorQuit";
import { Button, Dialog } from "../../ui";
import { composing } from "../../workbench/input";
import { FollowUpFields, ScopeFields, Timing } from "./AutomationFields";
import { AutomationReview } from "./AutomationReview";
import { type AutomationDraft, automationRequest, blankAutomation, isDirect, selectableSteps } from "./automation";
import { GrantHistory, type History } from "./GrantHistory";
import { problem, show } from "./model";
import { useAutomationApproval } from "./useAutomationApproval";
import { useAutomationData } from "./useAutomationData";
import s from "./Workflow.module.css";

type Props = { task?: string; run?: WorkflowRun; onClose(): void };
const start: History = { global: false, before: null };

export function AutomationDialog({ task, run, onClose }: Props) {
  // Keep the chosen target until the user explicitly opens another review.
  return <AutomationPage key={JSON.stringify([task, run?.id])} task={task} run={run} onClose={onClose} />;
}

function AutomationPage({ task, run: initialRun, onClose }: Props) {
  const [run, select] = useState(initialRun);
  const [initial] = useState(() => blankAutomation(task));
  const [input, set] = useState(initial);
  const [discard, ask] = useState(false);
  const [history, page] = useState<History>(start);
  const data = useAutomationData(run, input, history);
  const direct = !!run && isDirect(run, data.grant);
  const [saved, finish] = useState(false);
  const action = useAutomationApproval(data, input, run, () => {
    finish(true);
    page(start);
  });
  const modified =
    !saved &&
    !direct &&
    (input.instruction ||
      input.steps.length ||
      input.notBefore ||
      input.task !== initial.task ||
      input.trigger.type !== initial.trigger.type ||
      input.minutes !== initial.minutes ||
      input.maxCalls !== initial.maxCalls ||
      input.allowTransfer);
  useEditorDraft("자동 실행", modified ? input : undefined);
  const blocked = !!action.pending;
  const patch = (value: Partial<AutomationDraft>) => {
    if (action.busy()) return;
    if (value.task !== undefined) page(start);
    action.reset();
    set({ ...input, ...value });
  };
  const restart = () => {
    if (action.busy() || composing()) return;
    if (data.snapshot) select(data.snapshot);
    finish(false);
    page(start);
    set(blankAutomation(task));
    action.reset();
  };
  const close = () => {
    if (action.busy() || composing()) return;
    if (modified) ask(true);
    else onClose();
  };
  const { error } = automationRequest(input, run, Date.now());
  const { status, grant } = data;
  const editable = !direct && !saved && (!run || (!grant && !data.changed));
  return (
    <EditorDialog
      open
      title="자동 실행 관리"
      width={840}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        <>
          <Button
            disabled={!data.online || blocked}
            onClick={() => {
              action.reset();
              data.refresh();
            }}
          >
            다시 확인
          </Button>
          <Button disabled={blocked} onClick={close}>
            닫기
          </Button>
        </>
      }
    >
      <div className={s.stack}>
        <p>직접 허용한 조건에서만 자동 실행합니다. 외부 에이전트로 보내는 요청은 항상 직접 확인합니다.</p>
        {status && (
          <small>
            전체 · 허용 중 {status.active}건 · 접수 후 진행 중 {status.executing}건 · 처리 여부 확인 필요{" "}
            {status.uncertain}건
          </small>
        )}
        {!data.online && (
          <p role="alert">연결이 끊겼습니다. 입력은 보존됩니다. 연결 후 대상과 허용 내역을 확인하세요.</p>
        )}
        {data.listingError && <p role="alert">허용 내역을 확인할 수 없습니다. {problem(data.listingError)}</p>}
        {data.focusError && <p role="alert">대상을 확인할 수 없습니다. {problem(data.focusError)}</p>}
        {action.pending && (
          <p role="status">{action.pending === "read" ? "조건과 대상을 확인하는 중…" : "처리 결과를 기다리는 중…"}</p>
        )}
        {action.notice && <p role="alert">{action.notice}</p>}
        {action.confirmation && <p role="status">{action.confirmation}</p>}
        {action.lost && (
          <p role="alert">
            처리 여부를 확인하지 못했습니다. 다시 요청하지 않고 허용 내역을 조회합니다. 허용 ID ·{" "}
            {show(action.lost.request.id)}
          </p>
        )}
        {direct && <p>조건에 따라 한 번만 이어서 지시하는 실행입니다. 여기에서 남은 허용을 철회할 수 있습니다.</p>}
        {run && !direct && grant && <p>이 실행에는 이미 허용 내역이 있습니다. 한 실행에 한 번만 허용할 수 있습니다.</p>}
        {run && !direct && !grant && data.changed && (
          <div className={s.line}>
            <p role="alert">검토하던 실행 상태가 바뀌었습니다.</p>
            <Button disabled={blocked || !data.stable || !data.snapshot} onClick={restart}>
              새 상태로 다시 선택
            </Button>
            <Button disabled>자동 실행 미리 보기</Button>
          </div>
        )}
        {editable && (
          <fieldset className={s.fields} disabled={blocked}>
            {run ? (
              <ScopeFields input={input} patch={patch} run={run} />
            ) : (
              <FollowUpFields input={input} patch={patch} data={data} fixed={!!task} />
            )}
            {!run && grant && (
              <small className={s.notice}>이 대화에 이미 허용한 후속 지시가 있습니다. 아래 내역을 확인하세요.</small>
            )}
            {(!run || !!selectableSteps(run).length) && (
              <>
                <Timing input={input} patch={patch} required={!run && input.trigger.type === "atTime"} />
                {error && <small role="status">{error}</small>}
                <div className={s.line}>
                  <Button
                    variant="primary"
                    disabled={blocked || !!error || !data.ready || !!action.lost}
                    onClick={() => void action.prepare()}
                  >
                    자동 실행 미리 보기
                  </Button>
                  <small>미리 보기만으로 허용되지 않습니다.</small>
                </div>
              </>
            )}
          </fieldset>
        )}
        {saved && !run && !action.lost && !grant && (
          <div className={s.line}>
            <Button disabled={blocked || !data.stable} onClick={restart}>
              새 조건과 지시 작성
            </Button>
          </div>
        )}
        <GrantHistory
          data={data}
          task={input.task}
          run={run}
          history={history}
          change={page}
          blocked={blocked}
          revoke={action.revoke}
        />
      </div>
      {action.decision && (
        <AutomationReview
          decision={action.decision}
          data={data}
          ready={action.decisionReady}
          accept={() => void action.accept()}
          back={action.dismiss}
        />
      )}
      {discard && (
        <Dialog
          open
          title="자동 실행 설정 닫기"
          onOpenChange={(open) => {
            if (!open) ask(false);
          }}
          footer={
            <>
              <Button onClick={() => ask(false)}>계속 편집</Button>
              <Button
                variant="danger"
                onClick={() => {
                  if (!composing()) onClose();
                }}
              >
                입력 버리기
              </Button>
            </>
          }
        >
          <p>아직 허용하지 않은 설정을 버릴까요? 기존 허용과 진행 중인 작업은 그대로 남습니다.</p>
        </Dialog>
      )}
    </EditorDialog>
  );
}
