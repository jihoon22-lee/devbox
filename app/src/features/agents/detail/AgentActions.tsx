import { ChevronDown } from "lucide-react";
import { useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import { messageFor } from "../../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Banner, Button, ConfirmDialog, Dialog, Menu, Tooltip } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { useRegisterFolder } from "../../folders/useRegisterFolder";
import { useProjectTrust } from "../../projects/useProjectTrust";
import { MergePanel } from "../../source/merge/MergePanel";
import { ConversationRecovery } from "../ConversationRecovery";
import { useAskFirst } from "../chat/useAskFirst";
import { type AgentTask, chatRuns, isChat, ownerProject } from "../model";
import { useTerminalResume } from "../past/ResumeTerminal";
import s from "./Detail.module.css";
import { useAgentRefresh, useAgentResult } from "./data";
import { EndSession, endsInPlace, MissingWorktree } from "./EndSession";
import { ConflictBanner, GitButtons } from "./GitActions";
import { QueryError } from "./QueryError";
import { type EditIntent, ReviewDialogs } from "./ReviewDialogs";
import { UncommittedNotice } from "./UncommittedNotice";
import { useReviewAction } from "./useReviewAction";
import { useWorkspaceItems } from "./workspaceActions";

export function AgentActions({
  task,
  sessionAlive,
  sessionKnown = true,
  onInstruct,
  onResumePress,
  onResume,
  onShowTerminal,
  onTest,
}: {
  task: AgentTask;
  sessionAlive: boolean;
  sessionKnown?: boolean;
  onInstruct?: () => void;
  /** At the press of a button that starts the tool again; `onResume` runs after its answer. */
  onResumePress?: () => void;
  onResume?: () => void;
  onShowTerminal?: () => void;
  onTest?: (id: string) => void;
}) {
  const resume = useTerminalResume(),
    review = useRpcMutation("agents.review"),
    rebase = useRpcMutation("agents.rebase"),
    abort = useRpcMutation("agents.rebase_abort"),
    send = useRpcMutation("agents.send"),
    test = useRpcMutation("agents.test");
  const trust = useProjectTrust(`${task.id}:${task.projectId}:${task.state}`);
  const ask = useAskFirst();
  const chat = isChat(task);
  const owner = ownerProject(task);
  const registration = useRegisterFolder();
  const registrable =
    (task.location === "managed" || task.location === "directory") && registration.offered(task.workdir);
  // Kept by task ID, so the dialog never carries over to another task.
  const [ending, setEnding] = useState<{ id: string; missingGit?: boolean }>();
  const config = useRpcQuery("projects.config", { id: owner ?? "" }, { enabled: !!owner && task.state !== "closed" });
  const commits = useRpcQuery("agents.commits", { id: task.id }, { enabled: false });
  const rebaseStatus = useRpcQuery(
    "agents.rebase_status",
    { id: task.id },
    {
      enabled: !!task.worktreePath && task.state !== "closed",
      staleTime: 0,
      refetchOnWindowFocus: "always",
    },
  );
  const gone = !!task.worktreePath && rebaseStatus.error?.code === "agents.worktree_gone";
  // Git actions, discards and tests here all compare with a base branch.
  const endOnly = gone || endsInPlace(task);
  const based = task.baseBranch !== null && !endOnly;
  const discardable = !!owner && based;
  const apply = useAgentResult(),
    refresh = useAgentRefresh();
  const { state } = useRpcSession();
  // Kept by the pane: a failure shows also when its answer came while another tab was in front.
  const [preflightConflict, setConflict] = useKept<string[] | undefined>("actions.conflict", undefined);
  const rebaseConflict =
    rebaseStatus.isFetchedAfterMount && !rebaseStatus.isFetching && !rebaseStatus.error && rebaseStatus.data?.owned;
  const conflict = rebaseConflict ? rebaseStatus.data?.files : preflightConflict;
  const [mergeOpen, setMergeOpen] = useState(false);
  const [rebaseAsked, setRebaseAsked] = useState(false);
  const [preparing, setPreparing] = useState(false);
  const [error, setError] = useKept("actions.error", "");
  const [edit, setEdit] = useState<EditIntent>();
  const guard = useRef(false);
  const workspace = useWorkspaceItems(task, gone);
  const destructive = useReviewAction(task, setConflict, (missingGit) => setEnding({ id: task.id, missingGit }));
  const busy =
    resume.isPending ||
    review.isPending ||
    rebase.isPending ||
    abort.isPending ||
    send.isPending ||
    test.isPending ||
    destructive.busy ||
    ask.asking;
  const blocked = preparing || busy || trust.pending || state !== "ready";
  const run = async (operation: () => Promise<void>) => {
    if (guard.current || blocked) return;
    guard.current = true;
    setPreparing(true);
    setError("");
    try {
      await operation();
    } catch (error) {
      const failure = error instanceof RpcError ? error : new RpcError("internal");
      const message = messageFor(failure.code ?? "internal", failure.detail);
      setError(
        `${message.title} ${message.action ?? ""}${failure.diagnosticId ? ` · 진단 ${failure.diagnosticId}` : ""}`,
      );
    } finally {
      guard.current = false;
      setPreparing(false);
    }
  };
  const reflect = (confirmed = false) =>
    run(async () => {
      const moved = await ask.run("기준 반영", (answers) => rebase.mutateAsync({ id: task.id, ...answers }));
      // Cancelled: the confirmation it came from is still there.
      if (!moved) return setRebaseAsked(confirmed);
      setConflict(undefined);
      refresh();
    });
  // A rebase stops the agent tool first, so a tool that may still run stops only once the user
  // agrees. Until the session list is known, a running tool cannot be ruled out.
  const toolMayRun = chat ? chatRuns(task) : !task.toolExited && (sessionAlive || !sessionKnown);
  const askReflect = () => (toolMayRun ? setRebaseAsked(true) : void reflect());
  const runTest = () =>
    run(async () => {
      if (
        !owner ||
        !(await trust.ensure({
          id: owner,
          operation: "test",
          agentId: task.id,
          worktrees: [],
          worktree: null,
        }))
      )
        return;
      const result = await test.mutateAsync({ id: task.id });
      onTest?.(result.runId);
    });
  const createPr = () =>
    run(async () => {
      const result = await commits.refetch();
      if (result.error) throw result.error;
      setEdit({
        kind: "pr",
        body: `${task.prompt}\n\n${(result.data?.items ?? []).map((commit) => `- ${commit.sha.slice(0, 8)} ${commit.subject}`).join("\n")}`,
      });
    });
  const hasTest = !!config.data?.config.agent.test && !config.data.error;
  // The live tool waits for a choice or an answer in its terminal; the answer goes there, never through a send.
  const respond = !gone && !chat && sessionAlive && !task.toolExited && task.state === "waiting";
  if (task.state === "closed") return null;
  return (
    <>
      {respond && <Banner tone="warn">터미널에서 선택하거나 응답해 주세요.</Banner>}
      <div className={s.actions}>
        {/* A conversation is instructed in its tab, and has no terminal to go to. */}
        {chat || gone ? null : task.reason === "claude_conversation_missing" ? (
          <ConversationRecovery task={task} disabled={blocked} onPress={onResumePress} onStart={onResume} />
        ) : respond ? (
          <Button variant="primary" disabled={blocked} onClick={onShowTerminal}>
            터미널에서 응답
          </Button>
        ) : sessionAlive && !task.toolExited ? (
          <Button disabled={blocked} onClick={onInstruct}>
            이어서 지시
          </Button>
        ) : (
          <Button
            disabled={blocked || !sessionKnown || task.state === "preparing"}
            onClick={() =>
              void run(async () => {
                onResumePress?.();
                const updated = await resume.run(task);
                if (!updated) return;
                apply(updated);
                onResume?.();
              })
            }
          >
            {sessionKnown ? "재개" : "세션 확인 중…"}
          </Button>
        )}
        {task.worktreePath && based && (
          <GitButtons
            blocked={blocked}
            askReflect={askReflect}
            destructive={destructive}
            setEdit={setEdit}
            createPr={createPr}
          />
        )}
        <Menu
          trigger={
            <Button disabled={blocked}>
              더 보기 <ChevronDown size={14} aria-hidden="true" />
            </Button>
          }
          items={[
            ...(owner && based ? [{ label: "테스트 실행", disabled: !hasTest, onSelect: () => void runTest() }] : []),
            ...(gone
              ? []
              : [
                  {
                    label: "검토 시작",
                    disabled: !["running", "waiting", "idle"].includes(task.state),
                    onSelect: () =>
                      void run(async () => {
                        apply(await review.mutateAsync({ id: task.id }));
                      }),
                  },
                  ...workspace.items,
                ]),
            ...(registrable
              ? [
                  {
                    label: "프로젝트로 등록",
                    disabled: registration.pending,
                    onSelect: () => void registration.register(task.workdir),
                  },
                ]
              : []),
            ...(endOnly
              ? [{ label: "세션 끝내기", danger: true, afterClose: true, onSelect: () => setEnding({ id: task.id }) }]
              : []),
            ...(discardable
              ? [
                  {
                    label: task.worktreePath ? "폐기" : "세션 끝내기",
                    danger: true,
                    afterClose: true,
                    onSelect: () => void destructive.open({ kind: "discard" as const }),
                  },
                ]
              : []),
          ]}
        />
        {owner && based && !hasTest && (
          <Tooltip content=".devbox/devbox.toml의 [agent] test를 설정하세요">
            <span>테스트 설정 필요</span>
          </Tooltip>
        )}
      </div>
      {/* Wait for this tab's first answer, then preserve focus during background checks. */}
      {rebaseStatus.isFetchedAfterMount && rebaseStatus.isSuccess && rebaseStatus.data.owned === false && (
        <UncommittedNotice task={task} onCompose={onInstruct} />
      )}
      {trust.dialog}
      {trust.notice && <Banner tone="danger">{trust.notice}</Banner>}
      {error && <Banner tone="danger">{error}</Banner>}
      {gone ? (
        <MissingWorktree blocked={blocked} onEnd={() => setEnding({ id: task.id })} />
      ) : (
        <QueryError query={rebaseStatus} />
      )}
      {!gone && conflict && (
        <ConflictBanner
          task={task}
          conflict={conflict}
          rebaseConflict={rebaseConflict}
          blocked={blocked}
          sessionAlive={sessionAlive}
          run={run}
          apply={apply}
          send={send}
          abort={abort}
          setConflict={setConflict}
          setMergeOpen={setMergeOpen}
          askReflect={askReflect}
          onInstruct={onInstruct}
        />
      )}
      <ConfirmDialog
        open={rebaseAsked}
        title={`기준 반영 · ${task.title}`}
        body={`에이전트 도구를 멈추고 브랜치를 기준 위로 옮깁니다. ${chat ? "옮긴 뒤 지시를 보내면 이 대화를 이어서 엽니다." : "옮긴 뒤 이어서 지시하려면 [재개]를 누르세요."}`}
        confirmLabel="기준 반영"
        tone="primary"
        disabled={blocked}
        onConfirm={() => {
          setRebaseAsked(false);
          void reflect(true);
        }}
        onCancel={() => setRebaseAsked(false)}
      />
      <Dialog open={mergeOpen} onOpenChange={setMergeOpen} title="충돌 해결" width={1100}>
        {mergeOpen && owner && (
          <MergePanel target={{ projectId: owner, worktreeId: task.id }} initialPath={rebaseStatus.data?.files[0]} />
        )}
      </Dialog>
      {ending?.id === task.id && (
        <EndSession
          task={task}
          missingGit={ending.missingGit}
          running={toolMayRun}
          onClose={() => setEnding(undefined)}
        />
      )}
      <ReviewDialogs task={task} edit={edit} setEdit={setEdit} review={destructive} />
      {destructive.askDialogs}
      {resume.dialog}
      {workspace.dialog}
      {ask.dialogs}
    </>
  );
}
