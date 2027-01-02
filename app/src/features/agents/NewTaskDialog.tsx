import { useCallback, useId, useRef, useState } from "react";
import type { PastReason } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { resultUncertain } from "../../rpc/mutationAttempt";
import { useRpcQuery } from "../../rpc/query";
import { Button, Dialog, Select, TextArea } from "../../ui";
import { composing } from "../../workbench/input";
import { ProjectDataBoundary } from "../projects/ProjectData";
import { usePreferences } from "../settings/preferences";
import s from "./Agents.module.css";
import { useBranchName } from "./BranchName";
import { shown } from "./chat/unseen";
import { StartReferences } from "./context/StartReferences";
import { DelegationDialog } from "./delegation/DelegationDialog";
import { delegationState } from "./delegation/delegationText";
import { supportsDelegation } from "./delegation/pairs";
import { useComposeKeys } from "./detail/useComposeKeys";
import { BlockedReceivers, ConfirmReceiver } from "./handover/ConfirmReceiver";
import { HANDOVER_TITLE } from "./handover/HandoverDialog";
import { FixedPlace } from "./past/CarryOn";
import { pastText, toolName } from "./past/carryText";
import { permissionName } from "./past/terminalRights";
import { settingsLine } from "./start/chatMode";
import { choose, type StartChoice } from "./start/choices";
import { DraftChoice, DraftQuestion } from "./start/DraftChoice";
import { LocationField } from "./start/LocationField";
import { ModeField } from "./start/ModeField";
import { MoreFields, titleProblem } from "./start/MoreFields";
import { NoteNotice } from "./start/NoteNotice";
import { PresetMenu } from "./start/PresetMenu";
import { StartSettings } from "./start/StartSettings";
import { inProject } from "./start/startPlace";
import { toolOf } from "./start/startSend";
import { useStart } from "./start/useStart";
import { type Opening, useStartForm } from "./start/useStartForm";
import { TemplateButtons } from "./TemplateButtons";

const LOST_HANDOVER = "시작했는지 확인하지 못했습니다. 다시 누르면 먼저 확인합니다.";
const LOST = "시작했는지 확인하지 못했습니다. 연결된 뒤 [시작]을 다시 누르면, 이미 시작한 작업은 그대로 엽니다.";

/** What a start profile does not name is the tool's own setting, not what was chosen before. */
const EMPTY: Partial<StartChoice> = { model: undefined, effort: undefined, permission: undefined };

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCreated: (id: string) => void;
}
export function NewTaskDialog(props: Props) {
  return props.open ? (
    <ProjectDataBoundary>
      <DraftChoice open={props.open} onOpenChange={props.onOpenChange}>
        {(opening, replacing) => <NewTaskForm {...props} opening={opening} replacing={replacing} />}
      </DraftChoice>
    </ProjectDataBoundary>
  ) : null;
}

function NewTaskForm(props: Props & { opening: Opening; replacing: boolean }) {
  const { open, onOpenChange, onCreated, opening, replacing } = props;
  const uid = useId();
  const form = useStartForm(opening, replacing);
  const { draft, problem, update, reset, conflict, resolve, cancelHandover } = form;
  const { kind, prompt, title, past, handover } = draft;
  const guarded = !!(past || handover);
  const rules = inProject(kind);
  const instruction = useRef<HTMLTextAreaElement>(null);
  const focusInstruction = useCallback(() => instruction.current?.focus(), []);
  const showEnd = () => {
    const field = instruction.current;
    if (!field) return;
    field.setSelectionRange(field.value.length, field.value.length);
    field.focus();
    field.scrollTop = field.scrollHeight;
  };
  const badTitle = titleProblem(title);
  const branch = useBranchName(title, kind === "worktree", draft.branch, (next) => update({ branch: next }));
  const started = (id: string) => {
    onCreated(id);
    onOpenChange(false);
  };
  const start = useStart(draft, started, {
    ...form,
    valid: !badTitle && !branch.problem,
  });
  const { projects, profiles, project, profile, way, refusal, sending } = start;
  const ime = useRef(false);
  const [writing, setWriting] = useState(false);
  const { chat: prior } = start.earlier;
  const previous = prior?.chosen.permission && permissionName(prior, prior.chosen.permission);
  const { options } = start;
  const prompts = useRpcQuery("projects.prompts", { id: project?.id ?? "" }, { enabled: rules && !!project });
  const keys = useComposeKeys(`${kind}:${draft.projectId}`, start.start);
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  const change: typeof update = (patch) => {
    // A refusal of the folder does not describe another one.
    if (patch.kind !== undefined || patch.path !== undefined) start.forget();
    const { projectId } = patch;
    update({
      ...patch,
      // The way a task filled says nothing about the tool another place brings.
      ...(toolOf(options, { ...draft, ...patch }, projects.data?.items ?? []) !== profile && { mode: undefined }),
      // The branches of one project are none of another's.
      ...(projectId !== undefined &&
        draft.projectId &&
        projectId !== draft.projectId && { baseBranch: "", branch: null }),
    });
  };
  const pick = (patch: Partial<StartChoice>, tool = profile?.id) => {
    if (!tool) return;
    // A value that was refused is not the one that is chosen now.
    start.forget();
    // With the tool: another place must not bring one with other values.
    update({ ...choose(draft, tool, patch), profile: tool });
  };
  const { mode, choice, support } = way;
  const [editing, setEditing] = useState<string>();
  const { pairs, wrong } = start.delegation;
  const locked = start.asking || (sending && !!pairs);
  // While the tool is asked, last values are already there to be read.
  const told = mode === "chat" || (!mode && !!(choice.model ?? choice.effort ?? choice.permission));
  const line = [told && settingsLine(choice, support), pairs && "작업 위임 켜짐 · 대상 " + pairs.length + "개"]
    .filter(Boolean)
    .join(" · ");

  const queryError = profiles.error ?? (rules ? (projects.error ?? prompts.error) : null);
  const error = refusal ?? queryError;
  const message = error && messageFor(error.code, error.detail);
  // Some codes have a title only.
  const said =
    refusal?.code === "agents.past_unavailable"
      ? pastText((refusal.detail as { reason: PastReason }).reason, toolName(prior?.tool ?? profile?.id ?? ""))
      : message && [message.title, message.action].filter(Boolean).join(" ");
  const failure = resultUncertain(refusal) ? (handover ? LOST_HANDOVER : LOST) : guarded && said ? shown(said) : said;
  const folderRefused =
    !past &&
    kind === "directory" &&
    (refusal?.code === "agents.folder_invalid" || refusal?.code === "agents.folder_private");
  // [닫기], Esc and a click outside: ignored while the request is in flight, else they also drop a trust check.
  const canClose = !sending || start.canCancelPreview;
  const close = (value: boolean) => {
    if (canClose && !(guarded && (ime.current || composing()))) {
      if (handover) cancelHandover();
      start.cancel();
      onOpenChange(value);
    }
  };
  return (
    <>
      <Dialog
        open={open}
        onOpenChange={close}
        title={handover ? HANDOVER_TITLE : past ? "이어서 하기" : "새 에이전트 작업"}
        width={560}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          focusInstruction();
        }}
        footer={
          handover ? (
            <HandoverButtons start={start} cancel={() => close(false)} send={() => !ime.current && keys.submit()} />
          ) : (
            <>
              <Button
                disabled={!past && (sending || start.asking)}
                aria-disabled={(past && (sending || start.asking)) || undefined}
                onClick={() => {
                  if (sending || start.asking || ime.current) return;
                  start.cancel();
                  start.forget();
                  reset();
                }}
              >
                비우기
              </Button>
              <Button
                disabled={!past && !canClose}
                aria-disabled={(past && !canClose) || undefined}
                onClick={() => close(false)}
              >
                닫기
              </Button>
              <Button
                variant="primary"
                disabled={!past && (!start.ready || start.pending || start.asking)}
                aria-disabled={(past && (!start.ready || start.pending || start.asking)) || undefined}
                onClick={() => {
                  if (!past || (!ime.current && start.ready && !start.pending && !start.asking)) keys.submit();
                }}
              >
                {start.pending ? "시작 중…" : "시작"}
              </Button>
            </>
          )
        }
      >
        <form
          className={s.form}
          // A browser submits a form with one text field on Enter. Only [시작] and the keys below start.
          onCompositionStart={() => {
            ime.current = true;
            setWriting(true);
          }}
          onCompositionEnd={() => {
            ime.current = false;
            setWriting(false);
          }}
          onSubmit={(event) => event.preventDefault()}
          onKeyDown={(event) => {
            if (
              event.key === "Enter" &&
              !(guarded && ime.current) &&
              event.ctrlKey &&
              !event.defaultPrevented &&
              !event.nativeEvent.isComposing &&
              event.keyCode !== 229 &&
              !(
                event.target instanceof Element &&
                event.target.closest('[role="option"], [role="listbox"], [role="menu"], [role="combobox"]')
              )
            ) {
              event.preventDefault();
              if (!event.repeat) start.start();
            }
          }}
        >
          <fieldset className={s.places} disabled={locked} inert={locked}>
            {past ? (
              <FixedPlace draft={draft} start={start} />
            ) : (
              <>
                <StartTool start={start} uid={uid} update={update} pick={pick} />
                <LocationField
                  draft={draft}
                  onChange={change}
                  disabled={sending}
                  problem={problem}
                  refused={folderRefused ? (failure ?? undefined) : undefined}
                  draftProject={opening.stored?.projectId ?? opening.filled?.projectId ?? null}
                  onFolderChosen={focusInstruction}
                />
                {rules && (
                  <TemplateButtons
                    templates={prompts.data?.items ?? []}
                    disabled={!project || sending}
                    title={title}
                    baseBranch={kind === "worktree" ? draft.baseBranch : ""}
                    branch={branch.send}
                    project={project?.name ?? ""}
                    onFill={(next) => update({ prompt: next, truncated: undefined, note: undefined })}
                  />
                )}
              </>
            )}
            <StartReferences draft={draft} disabled={sending || locked} change={change} />
            <NoteNotice draft={draft} onShowEnd={showEnd} />
            <div className={s.field}>
              <label htmlFor={`${uid}-prompt`}>지시문</label>
              <TextArea
                {...keys.field}
                ref={instruction}
                id={`${uid}-prompt`}
                className={s.control}
                aria-describedby={`${uid}-prompt-help`}
                readOnly={sending}
                value={prompt}
                onChange={(event) => update({ prompt: event.target.value })}
                maxRows={10}
              />
              <p id={`${uid}-prompt-help`} className={s.muted}>
                {enterSends ? "Enter로 시작, Shift+Enter 줄바꿈" : "Ctrl+Enter로 시작"}
              </p>
              {profile?.hooks === "antigravity" && way.mode === "cli" && kind !== "worktree" && (
                <p role="status">
                  이 작업에는 작업 폴더가 없어 첫 지시를 보내지 않습니다. 터미널에 직접 입력해 주세요.
                </p>
              )}
            </div>
            <MoreFields
              draft={draft}
              onChange={update}
              titleProblem={badTitle}
              branch={branch}
              refusal={refusal ?? null}
              line={line}
              settings={<ChatOptions start={start} pick={pick} update={update} locked={locked} edit={setEditing} />}
              sending={sending}
              missing={!!way.missing || !!wrong}
            />
            {(handover || draft.context) && (
              <ConfirmReceiver
                receiver={start.receiver}
                disabled={sending || start.asking || way.asking || way.blocked || !prompt.trim()}
                offline={start.offline}
              />
            )}
            {past && previous && <p>앞의 대화에서는 {previous}이었습니다.</p>}
            {(!profiles.data || (rules && !projects.data)) && !queryError && (
              <p role="status">프로젝트와 도구를 불러오는 중…</p>
            )}
          </fieldset>
          {start.previousStart && <EarlierStart id={start.previousStart} open={started} />}
          {start.notice && <p role="alert">{start.notice}</p>}
          {!folderRefused && failure && <p role="alert">{failure}</p>}
          {guarded && (said || start.receiver.failed) && (
            <Button
              aria-disabled={sending || (!profiles.error && !start.ready) || undefined}
              onClick={() => {
                if (!sending && !ime.current) profiles.error ? void profiles.refetch() : start.start();
              }}
            >
              다시 시도
            </Button>
          )}
        </form>
      </Dialog>
      {editing && (
        <DelegationDialog
          of={{
            draft: {
              ...draft,
              ...choose(draft, editing, { permission: choice.permission }),
              delegation: pairs ? { tool: editing, pairs } : undefined,
            },
            tool: editing,
            onChange: (targets) => {
              if (!targets && draft.delegation?.tool !== editing) return;
              start.forget();
              update({ profile: editing, delegation: targets ? { tool: editing, pairs: targets } : undefined });
            },
          }}
          onClose={() => setEditing(undefined)}
        />
      )}
      {start.dialogs}
      {conflict && !writing && (
        <DraftQuestion
          onClose={() => resolve("cancel")}
          keep={() => resolve("keep")}
          replace={() => resolve("replace")}
        />
      )}
    </>
  );
}

function EarlierStart({ id, open }: { id: string; open(id: string): void }) {
  return (
    <div role="alert">
      먼저 보낸 내용으로 시작된 작업이 있습니다. 이 초안은 그대로 둡니다.{" "}
      <Button size="sm" onClick={() => open(id)}>
        열기
      </Button>
    </div>
  );
}

function HandoverButtons({
  start,
  cancel,
  send,
}: {
  start: ReturnType<typeof useStart>;
  cancel: () => void;
  send: () => void;
}) {
  const blocked = !start.ready || start.pending || start.asking;
  return (
    <>
      <Button aria-disabled={start.sending || undefined} onClick={cancel}>
        취소
      </Button>
      <Button variant="primary" aria-disabled={blocked || undefined} onClick={() => !blocked && send()}>
        확인 후 보내기
      </Button>
    </>
  );
}

interface ToolProps {
  start: ReturnType<typeof useStart>;
  update: ReturnType<typeof useStartForm>["update"];
  pick(patch: Partial<StartChoice>, tool?: string): void;
}

function StartTool({ start, uid, update, pick }: ToolProps & { uid: string }) {
  const { options, excluded, profile, profiles, way, sending } = start;
  const { mode } = way;
  return (
    <>
      <div className={s.tool}>
        <div className={`${s.field} ${s.half}`}>
          <label htmlFor={`${uid}-tool`}>도구</label>
          <Select
            id={`${uid}-tool`}
            className={s.control}
            label="도구"
            value={profile?.id ?? ""}
            onChange={(id) => {
              start.forget();
              // The way a task filled is that of its own tool.
              update({ profile: id, mode: undefined });
            }}
            disabled={sending}
            options={options.map((p) => ({ value: p.id, label: shown(p.label) }))}
          />
        </div>
        {profiles.data && (
          <PresetMenu
            profiles={options}
            values={profile && mode && { profile: profile.id, mode, settings: way.settings ?? {} }}
            disabled={sending}
            onPick={(preset) => pick({ ...EMPTY, ...preset.settings, mode: preset.mode }, preset.profile)}
          />
        )}
      </div>
      {!!excluded.length && <BlockedReceivers profiles={excluded} />}
      {profile && (
        <ModeField
          state={way}
          terminalUnavailable={start.terminalUnavailable}
          profile={profile}
          disabled={sending}
          onPick={(mode) => pick({ mode })}
        />
      )}
      {profiles.data?.items.length === 0 && <p>사용할 도구가 없습니다. 설정에서 에이전트 도구를 확인해 주세요.</p>}
    </>
  );
}

function ChatOptions({ start, pick, update, locked, edit }: ToolProps & { locked: boolean; edit(tool: string): void }) {
  const { profile, way, sending } = start;
  const { mode, choice, support } = way;
  const { pairs, wrong } = start.delegation;
  const available = start.canDelegate && supportsDelegation(support);
  return (
    mode === "chat" &&
    profile && (
      <>
        <StartSettings
          tool={profile.hooks === "none" ? `registered:${profile.id}` : profile.hooks}
          support={support}
          choice={choice}
          disabled={sending}
          // A value goes with its way: without it, it is lost when the tool cannot be asked.
          onChoose={(patch) => pick({ mode: "chat", ...patch })}
        />
        {(available || pairs) && (
          <div className={s.choices}>
            <span role="status">
              {wrong ? "작업 위임: 대상 " + wrong + "개를 다시 선택하세요" : delegationState(!!pairs)}
            </span>
            {available && (
              <Button
                size="sm"
                aria-label="작업 위임 설정…"
                disabled={sending || locked}
                onClick={() => edit(profile.id)}
              >
                설정…
              </Button>
            )}
            {!!wrong && (
              <Button
                size="sm"
                disabled={locked}
                onClick={() => {
                  start.forget();
                  update({ delegation: undefined });
                }}
              >
                작업 위임 빼기
              </Button>
            )}
          </div>
        )}
      </>
    )
  );
}
