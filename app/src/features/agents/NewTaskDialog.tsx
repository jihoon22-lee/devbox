import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useId, useRef } from "react";
import { RpcError } from "../../rpc/client";
import { messageFor } from "../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Dialog, Select, TextArea } from "../../ui";
import { isRegisteredProject, ProjectDataBoundary, useProjectData } from "../projects/ProjectData";
import { useProjectTrust } from "../projects/useProjectTrust";
import { usePreferences } from "../settings/preferences";
import { agentTaskKeys } from "./AgentData";
import s from "./Agents.module.css";
import { useBranchName } from "./BranchName";
import { useAskFirst } from "./chat/useAskFirst";
import { useComposeKeys } from "./detail/useComposeKeys";
import { rememberProfile } from "./lastProfile";
import { DraftChoice } from "./start/DraftChoice";
import { LocationField } from "./start/LocationField";
import { ModeField, useHeldStart, useStartMode } from "./start/ModeField";
import { MoreFields, titleProblem } from "./start/MoreFields";
import { NoteNotice } from "./start/NoteNotice";
import { useStartDraft } from "./start/startDraft";
import { inProject, startTarget } from "./start/startPlace";
import { sendAs, toolOf } from "./start/startSend";
import { type Opening, useStartForm } from "./start/useStartForm";
import { TemplateButtons } from "./TemplateButtons";

const LOST = "시작했는지 확인하지 못했습니다. 연결된 뒤 [시작]을 다시 누르면, 이미 시작한 작업은 그대로 엽니다.";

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

function NewTaskForm({
  open,
  onOpenChange,
  onCreated,
  opening,
  replacing,
}: Props & { opening: Opening; replacing: boolean }) {
  const uid = useId();
  const session = useRpcSession();
  const projects = useProjectData();
  const profiles = useRpcQuery("agents.profiles", {});
  const { draft, problem, update, record, reset } = useStartForm(opening, replacing);
  const { kind, prompt, title } = draft;
  const rules = inProject(kind);
  const project = projects.data?.items.find((p) => p.id === draft.projectId);
  // Only a list that was read can say so.
  const removed = !!projects.data && !projects.isError && !project;
  const options = profiles.data?.items ?? [];
  const profile = toolOf(options, draft, projects.data?.items ?? []);
  const prompts = useRpcQuery("projects.prompts", { id: project?.id ?? "" }, { enabled: rules && !!project });
  const create = useRpcMutation("agents.start");
  const target = `${kind}:${draft.projectId}`;
  const trust = useProjectTrust(target);
  const ask = useAskFirst();
  const way = useStartMode(profile?.id, draft);
  const mounted = useRef(true);
  const current = useRef(target);
  current.current = target;
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const qc = useQueryClient();
  const inFlight = useRef(false);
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
  // A request that may have arrived is sent again also when its project was removed since.
  const again = removed && !!draft.sent;
  const placed = rules ? (!!project && !projects.isError) || again : kind !== "directory" || draft.path !== "";
  const ready =
    session.state === "ready" &&
    placed &&
    !!profile &&
    !badTitle &&
    !branch.problem &&
    !way.blocked &&
    !profiles.isError;
  const submit = async () => {
    if (inFlight.current || !ready || !profile) return;
    const { mode } = way;
    if (way.asking || !mode) return waiting.hold();
    inFlight.current = true;
    // What is sent is what is stored, so the same draft sends the same request again. A link to a
    // project the list no longer has is dropped, but not from a request that may have arrived.
    const sent = {
      ...draft,
      profile: profile.id,
      projectId: !rules && !draft.sent && removed ? null : draft.projectId,
    };
    record({ profile: sent.profile, projectId: sent.projectId });
    try {
      // A project removed since cannot be asked about: the daemon finds the task of the request first.
      if (rules && project) {
        const id = sent.projectId!;
        const worktree = sent.kind === "worktree";
        if (!(await trust.ensure({ id, operation: "create", agentId: null, worktrees: [], worktree }))) return;
        if (!mounted.current || current.current !== target || !isRegisteredProject(qc, id)) return;
      }
      const request = {
        requestId: sent.requestId,
        target: startTarget(sent),
        title: sent.title.trim() || null,
        profile: sent.profile,
        prompt: sent.prompt,
        mode,
      };
      const result = await ask.run(
        "시작",
        (answers) => sendAs(record, mode, () => create.mutateAsync({ ...request, ...answers })),
        sent.kind === "worktree" ? {} : undefined,
      );
      if (!result) return;
      rememberProfile(rules ? sent.projectId! : undefined, sent.profile);
      useStartDraft.getState().clear();
      // A mutation result has no list revision. Cache only its own detail, then
      // refresh the authoritative list without treating refresh failure as create failure.
      qc.setQueryData(["agents.get", { id: result.id }], result);
      for (const queryKey of agentTaskKeys(result.id)) void qc.invalidateQueries({ queryKey }).catch(() => {});
      onCreated(result.id);
      onOpenChange(false);
    } catch (error) {
      // The number already made a task with other content. It is kept, so a press without a change
      // cannot start a second one.
      if (error instanceof RpcError && error.code === "agents.request_reused") record({ reused: true }, sent.requestId);
    } finally {
      inFlight.current = false;
    }
  };
  const waiting = useHeldStart(way, draft, profile?.id, ready, () => void submit());
  const starting = create.isPending || waiting.held;
  const keys = useComposeKeys(target, () => void submit());
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  const change: typeof update = (patch) => {
    // A refusal of the folder does not describe another one.
    if (patch.kind !== undefined || patch.path !== undefined) create.reset();
    // A way chosen or filled for one tool says nothing about the tool another place brings.
    const next = toolOf(options, { ...draft, ...patch }, projects.data?.items ?? []);
    update(next === profile ? patch : { ...patch, mode: undefined });
  };
  const queryError = profiles.error ?? (rules ? (projects.error ?? prompts.error) : null);
  const error = create.error ?? queryError;
  const message = error && messageFor(error.code, error.detail);
  // Some codes have a title only.
  const said = message && [message.title, message.action].filter(Boolean).join(" ");
  const folderRefused =
    kind === "directory" &&
    (create.error?.code === "agents.folder_invalid" || create.error?.code === "agents.folder_private");
  // [닫기], Esc and a click outside: ignored while the request is in flight, else they also drop a trust check.
  const close = (value: boolean) => {
    if (!create.isPending) {
      trust.cancel();
      onOpenChange(value);
    }
  };
  return (
    <>
      <Dialog
        open={open}
        onOpenChange={close}
        title="새 에이전트 작업"
        width={560}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          focusInstruction();
        }}
        footer={
          <>
            <Button
              disabled={create.isPending || trust.pending || ask.asking}
              onClick={() => {
                trust.cancel();
                create.reset();
                reset();
              }}
            >
              비우기
            </Button>
            <Button disabled={create.isPending} onClick={() => close(false)}>
              닫기
            </Button>
            <Button
              variant="primary"
              disabled={!ready || starting || trust.pending || ask.asking}
              onClick={keys.submit}
            >
              {starting ? "시작 중…" : "시작"}
            </Button>
          </>
        }
      >
        <form
          className={s.form}
          // A browser submits a form with one text field on Enter. Only [시작] and the keys below start.
          onSubmit={(event) => event.preventDefault()}
          onKeyDown={(event) => {
            if (
              event.key === "Enter" &&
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
              if (!event.repeat) void submit();
            }
          }}
        >
          <div className={`${s.field} ${s.half}`}>
            <label htmlFor={`${uid}-tool`}>도구</label>
            <Select
              id={`${uid}-tool`}
              className={s.control}
              label="도구"
              value={profile?.id ?? ""}
              // A way chosen for one tool says nothing about another.
              onChange={(id) => update({ profile: id, mode: undefined })}
              disabled={create.isPending}
              options={options.map((p) => ({ value: p.id, label: p.label }))}
            />
          </div>
          {profile && (
            <ModeField
              state={way}
              profile={profile}
              disabled={create.isPending}
              // With the tool: a change of project must not carry the choice to another one.
              onPick={(mode) => update({ mode, modeFilled: false, profile: profile.id })}
            />
          )}
          {profiles.data?.items.length === 0 && <p>사용할 도구가 없습니다. 설정에서 에이전트 도구를 확인해 주세요.</p>}
          <LocationField
            draft={draft}
            onChange={change}
            disabled={create.isPending}
            problem={problem}
            refused={folderRefused ? (said ?? undefined) : undefined}
            draftProject={opening.stored?.projectId ?? opening.filled?.projectId ?? null}
            onFolderChosen={focusInstruction}
          />
          {rules && (
            <TemplateButtons
              templates={prompts.data?.items ?? []}
              disabled={!project || create.isPending}
              title={title}
              baseBranch={kind === "worktree" ? draft.baseBranch : ""}
              branch={branch.send}
              project={project?.name ?? ""}
              onFill={(next) => update({ prompt: next, truncated: undefined, note: undefined })}
            />
          )}
          <NoteNotice draft={draft} onShowEnd={showEnd} />
          <div className={s.field}>
            <label htmlFor={`${uid}-prompt`}>지시문</label>
            <TextArea
              {...keys.field}
              ref={instruction}
              id={`${uid}-prompt`}
              className={s.control}
              aria-describedby={`${uid}-prompt-help`}
              value={prompt}
              onChange={(event) => update({ prompt: event.target.value })}
              maxRows={10}
            />
            <p id={`${uid}-prompt-help`} className={s.muted}>
              {enterSends ? "Enter로 시작, Shift+Enter 줄바꿈" : "Ctrl+Enter로 시작"}
            </p>
            {profile?.hooks === "antigravity" && way.mode === "cli" && kind !== "worktree" && (
              <p role="status">이 작업에는 작업 폴더가 없어 첫 지시를 보내지 않습니다. 터미널에 직접 입력해 주세요.</p>
            )}
          </div>
          <MoreFields draft={draft} onChange={update} titleProblem={badTitle} branch={branch} refusal={create.error} />
          {(!profiles.data || (rules && !projects.data)) && !queryError && (
            <p role="status">프로젝트와 도구를 불러오는 중…</p>
          )}
          {trust.notice && <p role="alert">{trust.notice}</p>}
          {!folderRefused && !ask.asking && said && (
            <p role="alert">{create.error?.code === "connection_lost" ? LOST : said}</p>
          )}
        </form>
      </Dialog>
      {trust.dialog}
      {ask.dialogs}
    </>
  );
}
