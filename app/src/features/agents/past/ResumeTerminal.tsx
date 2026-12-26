import { useEffect, useRef, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { TerminalPlan } from "../../../rpc/gen/rpc";
import { useRpcMutation } from "../../../rpc/query";
import { useRpc } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { asRpcError } from "../chat/submission";
import { shown } from "../chat/unseen";
import { FolderConsent } from "../handover/ConfirmReceiver";
import type { AgentTask } from "../model";

interface Question {
  task: AgentTask;
  plan: TerminalPlan;
  fresh: boolean;
  answer(yes: boolean): void;
}

export function TerminalSettings({ plan }: { plan: TerminalPlan }) {
  return (
    <>
      {plan.folderSettings === "exclude" && <p>터미널에서도 이 폴더의 도구 설정을 불러오지 않습니다.</p>}
      {plan.folderSettings === "allow" && <p>터미널에서도 이 폴더의 도구 설정을 사용할 수 있습니다.</p>}
      {plan.folderFiles?.map((file) => (
        <p key={file}>
          <code>{shown(file)}</code>
        </p>
      ))}
      {!!plan.moreFolderFiles && <p>외 {plan.moreFolderFiles}개</p>}
      {plan.rights.map((name) => (
        <p key={name}>
          프로필의 명령에 든 <code>{shown(name)}</code>도 터미널에서 적용됩니다.
        </p>
      ))}
      {!!plan.rights.length && <p>프로필의 선택지가 위 권한보다 우선할 수 있습니다.</p>}
      {!plan.rightsKnown && <p>프로필의 명령이 어떤 권한을 주는지 모두 확인하지 못했습니다.</p>}
    </>
  );
}

function ResumeQuestion({ task, plan, fresh, answer }: Question) {
  const [allowed, setAllowed] = useState(false);
  const needs = plan.folderSettings === "confirm";
  return (
    <Dialog
      open
      title={fresh ? "새 대화로 시작할까요?" : "터미널에서 재개할까요?"}
      onOpenChange={() => answer(false)}
      footer={
        <>
          <Button onClick={() => answer(false)}>취소</Button>
          <Button variant="primary" disabled={needs && !allowed} onClick={() => answer(true)}>
            {fresh ? "새 대화로 시작" : "재개"}
          </Button>
        </>
      }
    >
      <p>
        {shown(task.title)} · {shown(task.profile)} · {shown(task.workdir)}
      </p>
      {plan.session && task.sessionId && task.sessionId !== plan.session && (
        <p>도구가 종료되기 전에 대화가 바뀌었을 수 있습니다. 이어서 할 대화 ID를 확인해 주세요.</p>
      )}
      {plan.session && (
        <p>
          이어서 할 대화 ID <code>{shown(plan.session)}</code>
        </p>
      )}
      {plan.carriedPermission ? (
        <p>시작 명령에 넣을 권한은 {shown(plan.carriedPermission)}입니다.</p>
      ) : (
        <p>시작 명령에는 권한을 따로 넣지 않습니다.</p>
      )}
      <TerminalSettings plan={plan} />
      {needs && <FolderConsent checked={allowed} disabled={false} choose={setAllowed} />}
    </Dialog>
  );
}

/** A changed conversation or folder needs its own confirmation, including during bulk resume. */
export function useTerminalPlan() {
  const client = useRpc();
  const [question, setQuestion] = useState<Question>();
  const [reading, setReading] = useState(false);
  const [failure, setFailure] = useState<RpcError>();
  const cancel = useRef<(() => void) | undefined>(undefined);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      cancel.current?.();
    };
  }, []);
  const confirm = async (task: AgentTask, fresh = false) => {
    const { id } = task;
    setFailure(undefined);
    setReading(true);
    try {
      const plan = await client.call("agents.terminal_plan", { id });
      if (!mounted.current) return;
      if (fresh || plan.needsConfirmation) {
        const ok = await new Promise<boolean>((answer) => {
          cancel.current = () => answer(false);
          setQuestion({ task, plan, fresh, answer });
        });
        cancel.current = undefined;
        setQuestion(undefined);
        if (!ok || !mounted.current) return;
      }
      return plan.plan;
    } catch (cause) {
      setFailure(asRpcError(cause));
      throw cause;
    } finally {
      setReading(false);
    }
  };
  return {
    confirm,
    error: failure,
    isPending: reading,
    dialog: question && <ResumeQuestion key={question.plan.plan} {...question} />,
  };
}

export function useTerminalResume() {
  const consent = useTerminalPlan();
  const resume = useRpcMutation("agents.resume");
  const run = async (task: AgentTask) => {
    const { id } = task;
    if (!task.wasChat) {
      try {
        return await resume.mutateAsync({ id });
      } catch (cause) {
        const { code, detail } = asRpcError(cause);
        if (
          !task.sessionId ||
          code !== "agents.session_metadata" ||
          !detail ||
          typeof detail !== "object" ||
          !("diagnostic" in detail) ||
          detail.diagnostic !== "ambiguous"
        )
          throw cause;
        resume.reset();
      }
    }
    const plan = await consent.confirm(task);
    if (plan) return resume.mutateAsync({ id, plan });
  };
  return {
    run,
    error: consent.error ?? resume.error,
    isPending: consent.isPending || resume.isPending,
    dialog: consent.dialog,
  };
}
