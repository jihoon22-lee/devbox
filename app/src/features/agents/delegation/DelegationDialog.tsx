import { type ReactNode, useState } from "react";
import type { RpcError } from "../../../rpc/client";
import type { AgentTask, ChatConversation, Delegation, Rights } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { Button, ConfirmDialog, Dialog } from "../../../ui";
import { useOptionalProjectData } from "../../projects/ProjectData";
import s from "../Agents.module.css";
import { shown } from "../chat/unseen";
import { toolLabel } from "../model";
import { choiceOf } from "../start/choices";
import type { StartDraft } from "../start/startDraft";
import { delegationState } from "./delegationText";
import { PairForm } from "./PairForm";
import { PairList } from "./PairList";
import { fits, fromSeen, type PairDraft, stepsFor } from "./pairs";
import { useDelegation } from "./useDelegation";

type Existing = { task: AgentTask; chat: ChatConversation };
type Draft = { draft: StartDraft; tool: string; onChange(pairs: PairDraft[] | undefined): void };
interface Props {
  of: Existing | Draft;
  onClose(): void;
}

export function DelegationDialog({ of, onClose }: Props): ReactNode {
  return "task" in of ? <Conversation of={of} onClose={onClose} /> : <NewTask of={of} onClose={onClose} />;
}
function Conversation({ of, onClose }: { of: Existing; onClose(): void }) {
  const { now, save, busy, refusal, dialogs } = useDelegation(of.task, of.chat);
  if (!now)
    return (
      <Dialog
        open
        title="작업 위임"
        onOpenChange={(open) => !open && onClose()}
        footer={<Button onClick={onClose}>취소</Button>}
      >
        {refusal ? (
          <p role="alert">{messageText(refusal.code, refusal.detail)}</p>
        ) : (
          <p role="status">설정을 불러오는 중…</p>
        )}
      </Dialog>
    );
  return (
    <>
      <Editor
        of={of}
        onClose={onClose}
        now={now}
        step={now.step ?? undefined}
        busy={busy}
        refusal={refusal}
        onSave={async (enabled, pairs) => {
          if (await save(enabled, pairs)) onClose();
        }}
      />
      {dialogs}
    </>
  );
}
function NewTask({ of, onClose }: { of: Draft; onClose(): void }) {
  const { tool, draft } = of;
  const support = useRpcQuery("agents.capabilities", { profile: tool }).data;
  const step = stepsFor(support, choiceOf(draft, tool, support).permission)?.parent;
  return (
    <Editor
      of={of}
      onClose={onClose}
      step={step}
      busy={false}
      onSave={(enabled, pairs) => {
        of.onChange(enabled ? pairs : undefined);
        onClose();
      }}
    />
  );
}

function Editor({
  of,
  now,
  step,
  busy,
  refusal,
  onSave,
  onClose,
}: Props & {
  now?: Delegation;
  step?: Rights;
  busy: boolean;
  refusal?: RpcError;
  onSave(enabled: boolean, pairs: PairDraft[]): void;
}) {
  const tools = useRpcQuery("agents.profiles", {});
  const profiles = tools.data?.items ?? [];
  const projects = useOptionalProjectData();
  const task = "task" in of ? of.task : undefined;
  const draft = "draft" in of ? of.draft : undefined;
  const profile = "tool" in of ? of.tool : of.task.profile;
  const projectId = "task" in of ? of.task.projectId : of.draft.projectId;
  const project = projects?.data?.items.find((item) => item.id === projectId);
  const folder =
    task?.workdir ?? (draft?.kind === "directory" ? draft.path : draft?.kind === "project" ? project?.path : undefined);
  const baseBranch = task?.baseBranch ?? draft?.baseBranch ?? "";
  const initial = draft?.delegation?.tool === profile ? draft.delegation.pairs : undefined;
  const [pairs, setPairs] = useState<PairDraft[]>(() => now?.pairs.map(fromSeen) ?? initial ?? []);
  const [enabled, setEnabled] = useState(now?.enabled ?? !!initial);
  const [edit, setEdit] = useState<{ index: number; recheck: boolean }>();
  const [toggled, setToggled] = useState(false);
  const [editedTargets, setEditedTargets] = useState(false);
  const [discard, setDiscard] = useState(false);
  const [reviewed, setReviewed] = useState<RpcError>();
  const [fixed, setFixed] = useState<RpcError>();
  const conflict = refusal?.code === "agents.delegation_changed" && refusal !== reviewed;
  const current = conflict ? now?.pairs.map(fromSeen) : undefined;
  const invalid = refusal?.code === "agents.pair_invalid" && fixed !== refusal;
  const blocked =
    busy ||
    !tools.data ||
    !step ||
    conflict ||
    !!edit ||
    (enabled && (!pairs.length || (!task && pairs.some((p) => !fits(p.step, step)))));
  const reopen =
    enabled &&
    !now?.enabled &&
    now?.link === "off" &&
    "chat" in of &&
    of.chat.process === "on" &&
    !of.chat.turn &&
    of.chat.sending === null &&
    !of.chat.requests.length &&
    of.chat.compacting === null &&
    of.chat.stopping === null;
  const close = () => {
    if (busy) return;
    if (toggled || editedTargets) setDiscard(true);
    else onClose();
  };
  const update = (next: PairDraft[]) => {
    setPairs(next);
    setEditedTargets(true);
    setFixed(refusal);
    setEdit(undefined);
  };
  return (
    <>
      <Dialog
        open
        title="작업 위임"
        width={590}
        onOpenChange={(open) => !open && close()}
        footer={
          <>
            <Button disabled={busy} onClick={close}>
              취소
            </Button>
            <Button disabled={blocked} variant="primary" onClick={() => onSave(enabled, pairs)}>
              저장
            </Button>
          </>
        }
      >
        <fieldset className={s.places} disabled={busy}>
          {!tools.data ? (
            tools.error ? (
              <p role="alert">{messageText(tools.error.code, tools.error.detail)}</p>
            ) : (
              <p role="status">도구를 불러오는 중…</p>
            )
          ) : !step ? (
            <p role="alert">{messageText("agents.delegation_step")}</p>
          ) : (
            <>
              <p>
                켜면 {shown(toolLabel(profiles, profile))}가 아래 대상에 스스로 작업을 맡깁니다. 지시와 결과가 도구
                사이를 오가고, 맡은 도구의 구독 사용량이나 비용이 들며, 파일이 바뀔 수 있습니다.
              </p>
              <p>
                이 대화에서 모두 {now?.limit ?? 3}번, 함께 {now?.runningLimit ?? 2}개까지 맡깁니다. 맡은 작업은 다시
                맡기지 못합니다.
              </p>
              {task?.continues && now && (
                <p>
                  앞 대화에서 {now.used}번 썼습니다. {Math.max(0, now.limit - now.used)}번 남았습니다.
                </p>
              )}
              <label className={s.check}>
                <input
                  type="checkbox"
                  checked={enabled}
                  onChange={(e) => {
                    setEnabled(e.target.checked);
                    setToggled(true);
                  }}
                />
                작업 위임 켜기
              </label>
              <div className={s.choices}>
                <strong>맡길 대상</strong>
                <Button
                  size="sm"
                  disabled={!profiles.length || pairs.length >= 8}
                  onClick={() => setEdit({ index: pairs.length, recheck: false })}
                >
                  대상 추가
                </Button>
              </div>
              <PairList
                pairs={pairs}
                profiles={profiles}
                parent={draft ? step : undefined}
                current={current}
                refusal={invalid ? refusal : undefined}
                onEdit={(index, recheck) => setEdit({ index, recheck })}
                onRemove={(index) => update(pairs.filter((_, i) => i !== index))}
              />
              <p>
                폴더는 시작하는 곳입니다. 그 밖의 파일을 막지는 않습니다. 도구가 스스로 만드는 내부 작업은 세지
                않습니다.
              </p>
              <p>권한은 도구마다 뜻이 다릅니다. 도구 설정에서 이미 허용해 둔 일은 묻지 않고 실행할 수 있습니다.</p>
              {!enabled && editedTargets && (
                <p role="status">꺼진 채로 저장하면 맡길 대상의 변경은 저장하지 않습니다.</p>
              )}
              {reopen && <p role="status">켜려면 도구를 다시 엽니다. 대화는 이어집니다.</p>}
            </>
          )}
          {refusal && refusal.code !== "agents.pair_invalid" && refusal !== reviewed && (
            <p role="alert">{messageText(refusal.code, refusal.detail)}</p>
          )}
          {conflict && current && (
            <div>
              <strong>다른 창에서 바뀜</strong>
              <p>{delegationState(!!now?.enabled)}</p>
              <PairList profiles={profiles} pairs={current} />
              <Button onClick={() => setReviewed(refusal)}>바뀐 설정 확인</Button>
            </div>
          )}
        </fieldset>
      </Dialog>
      {edit && step && (
        <PairForm
          parent={{ id: task?.id, profile, projectId, folder, baseBranch, step }}
          profiles={profiles}
          names={pairs.filter((_, i) => i !== edit.index).map((p) => p.name)}
          original={pairs[edit.index]}
          rechecking={edit.recheck}
          onConfirm={(pair) => {
            const next = [...pairs];
            next[edit.index] = pair;
            update(next);
          }}
          onClose={() => setEdit(undefined)}
        />
      )}
      {discard && (
        <ConfirmDialog
          open
          title="변경을 버릴까요?"
          body="저장하지 않은 작업 위임 설정이 사라집니다."
          confirmLabel="버리기"
          onConfirm={onClose}
          onCancel={() => setDiscard(false)}
        />
      )}
    </>
  );
}
