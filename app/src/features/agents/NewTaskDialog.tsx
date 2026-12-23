import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import { messageFor } from "../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, Dialog, Select, TextArea } from "../../ui";
import { isRegisteredProject, ProjectDataBoundary, useProjectData } from "../projects/ProjectData";
import { useProjectTrust } from "../projects/useProjectTrust";
import { agentTaskKeys } from "./AgentData";
import s from "./Agents.module.css";
import { useBranchName } from "./BranchName";
import { rememberedProfile, rememberProfile } from "./lastProfile";
import { LocationField } from "./start/LocationField";
import { MoreFields, titleProblem } from "./start/MoreFields";
import { useStartDraft } from "./start/startDraft";
import { inProject, startTarget } from "./start/startPlace";
import { type Opening, useStartForm } from "./start/useStartForm";
import { TemplateButtons } from "./TemplateButtons";
import { useAgentsUi } from "./ui";

const LOST = "시작했는지 확인하지 못했습니다. 연결된 뒤 [시작]을 다시 누르면, 이미 시작한 작업은 그대로 엽니다.";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCreated: (id: string) => void;
}
export function NewTaskDialog(props: Props) {
  return props.open ? (
    <ProjectDataBoundary>
      <NewTaskOpening {...props} />
    </ProjectDataBoundary>
  ) : null;
}

/** Decides what the form starts from: a written draft is not replaced without asking. */
function NewTaskOpening(props: Props) {
  // Read once: from here on the form is the user's.
  const [asked] = useState(() => {
    const { draft, source } = useAgentsUi.getState();
    return { filled: draft, source: source ?? null, stored: useStartDraft.getState().draft };
  });
  const conflicts = !!asked.filled && !!asked.stored?.prompt.trim();
  const [choice, setChoice] = useState<"keep" | "replace">();
  if (conflicts && !choice)
    return (
      <Dialog
        open={props.open}
        onOpenChange={props.onOpenChange}
        title="쓰던 초안을 바꿀까요?"
        footer={
          <>
            <Button onClick={() => setChoice("keep")}>초안 열기</Button>
            <Button variant="danger" onClick={() => setChoice("replace")}>
              바꾸기
            </Button>
          </>
        }
      />
    );
  // A filled opener wins over a draft with no instruction, and over a written one only by [바꾸기].
  const stored = !asked.filled || choice === "keep" ? asked.stored : undefined;
  return <NewTaskForm {...props} opening={{ ...asked, stored }} replacing={choice === "replace"} />;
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
  const { draft, problem, update, reset } = useStartForm(opening, replacing);
  const { kind, prompt, title } = draft;
  const rules = inProject(kind);
  const project = projects.data?.items.find((p) => p.id === draft.projectId);
  const options = profiles.data?.items ?? [];
  // A remembered tool that was removed since is ignored.
  const profile =
    options.find((p) => p.id === draft.profile) ??
    options.find((p) => p.id === rememberedProfile(rules ? project?.id : undefined)) ??
    options[0];
  const prompts = useRpcQuery("projects.prompts", { id: project?.id ?? "" }, { enabled: rules && !!project });
  const create = useRpcMutation("agents.start");
  const target = `${kind}:${draft.projectId}`;
  const trust = useProjectTrust(target);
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
  const badTitle = titleProblem(title);
  const branch = useBranchName(title, kind === "worktree", draft.branch, (next) => update({ branch: next }));
  // devbox keeps Antigravity's connection beside the work folder, so it starts nowhere else yet.
  const needsFolder = profile?.hooks === "antigravity" && kind !== "worktree";
  const placed = rules ? !!project && !projects.isError : kind !== "directory" || draft.path !== "";
  const ready =
    session.state === "ready" &&
    placed &&
    !!profile &&
    !needsFolder &&
    !badTitle &&
    !branch.problem &&
    !profiles.isError;
  const submit = async () => {
    if (inFlight.current || !ready || !profile) return;
    inFlight.current = true;
    // What is sent is what is stored, so the same draft sends the same request again. A link to a
    // project the list no longer has is dropped.
    const sent = {
      ...draft,
      profile: profile.id,
      projectId: !rules && projects.data && !project ? null : draft.projectId,
    };
    update({ profile: sent.profile, projectId: sent.projectId });
    try {
      if (rules) {
        const id = sent.projectId!;
        const worktree = sent.kind === "worktree";
        if (!(await trust.ensure({ id, operation: "create", agentId: null, worktrees: [], worktree }))) return;
        if (!mounted.current || current.current !== target || !isRegisteredProject(qc, id)) return;
      }
      const result = await create.mutateAsync({
        requestId: sent.requestId,
        target: startTarget(sent),
        title: sent.title.trim() || null,
        profile: sent.profile,
        prompt: sent.prompt,
      });
      rememberProfile(rules ? sent.projectId! : undefined, sent.profile);
      useStartDraft.getState().clear();
      // A mutation result has no list revision. Cache only its own detail, then
      // refresh the authoritative list without treating refresh failure as create failure.
      qc.setQueryData(["agents.get", { id: result.id }], result);
      for (const queryKey of agentTaskKeys(result.id)) void qc.invalidateQueries({ queryKey }).catch(() => {});
      onCreated(result.id);
      onOpenChange(false);
    } catch (error) {
      // The number already made a task with other content: the next [시작] is a request of its own.
      if (error instanceof RpcError && error.code === "agents.request_reused")
        update({ requestId: crypto.randomUUID() });
    } finally {
      inFlight.current = false;
    }
  };
  const change: typeof update = (patch) => {
    // A refusal of the folder does not describe another one.
    if (patch.kind !== undefined || patch.path !== undefined) create.reset();
    update(patch);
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
              disabled={create.isPending || trust.pending}
              onClick={() => {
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
              disabled={!ready || create.isPending || trust.pending}
              onClick={() => void submit()}
            >
              {create.isPending ? "시작 중…" : "시작"}
            </Button>
          </>
        }
      >
        <form
          className={s.form}
          onSubmit={(event) => {
            event.preventDefault();
            void submit();
          }}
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
              onChange={(id) => update({ profile: id })}
              disabled={create.isPending}
              options={options.map((p) => ({ value: p.id, label: p.label }))}
            />
          </div>
          {needsFolder && <p role="status">Antigravity는 아직 작업 폴더에서만 시작할 수 있습니다.</p>}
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
              onFill={(next) => update({ prompt: next })}
            />
          )}
          {draft.truncated && <p role="status">노트 내용이 길어 처음 64 KiB만 지시문에 넣었습니다.</p>}
          <div className={s.field}>
            <label htmlFor={`${uid}-prompt`}>지시문</label>
            <TextArea
              ref={instruction}
              id={`${uid}-prompt`}
              className={s.control}
              aria-describedby={`${uid}-prompt-help`}
              value={prompt}
              onChange={(event) => update({ prompt: event.target.value })}
              maxRows={10}
            />
            <p id={`${uid}-prompt-help`} className={s.muted}>
              Ctrl+Enter로 시작
            </p>
          </div>
          <MoreFields draft={draft} onChange={update} titleProblem={badTitle} branch={branch} />
          {(!profiles.data || (rules && !projects.data)) && !queryError && (
            <p role="status">프로젝트와 도구를 불러오는 중…</p>
          )}
          {trust.notice && <p role="alert">{trust.notice}</p>}
          {!folderRefused && said && <p role="alert">{create.error?.code === "connection_lost" ? LOST : said}</p>}
        </form>
      </Dialog>
      {trust.dialog}
    </>
  );
}
