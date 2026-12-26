import { useQueryClient } from "@tanstack/react-query";
import { createElement, Fragment, type ReactNode, useEffect, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { useToasts } from "../../../ui";
import { composing } from "../../../workbench/input";
import { isRegisteredProject, useProjectData } from "../../projects/ProjectData";
import { useProjectTrust } from "../../projects/useProjectTrust";
import { agentTaskKeys } from "../AgentData";
import { wasDeleted } from "../chat/parts/parts";
import { useAskFirst } from "../chat/useAskFirst";
import { latestDraft, putLast } from "../detail/drafts";
import { terminalTakesPrompt, useReceiver } from "../handover/ConfirmReceiver";
import { rememberProfile } from "../lastProfile";
import type { AgentTask } from "../model";
import { AloneDialog } from "../past/AloneDialog";
import { useEarlier } from "../past/CarryOn";
import { placeOf, rememberStart } from "./choices";
import { useHeldStart, useStartMode } from "./ModeField";
import type { StartDraft } from "./startDraft";
import { inProject, startTarget } from "./startPlace";
import { sendAs, toolOf } from "./startSend";
import type { useStartForm } from "./useStartForm";

interface Form {
  ownsDraft(): boolean;
  clearSent(sent: StartDraft): void;
  source: ReturnType<typeof useStartForm>["source"];
  onHeld?(id: string): void;
  update: ReturnType<typeof useStartForm>["update"];
  record: ReturnType<typeof useStartForm>["record"];
  /** Whether what was written in the form can be sent. */
  valid: boolean;
}

/**
 * The only way a new task starts. The tool, the way and the values it gives the form to show are the
 * ones it sends.
 */
export function useStart(
  draft: StartDraft,
  onStarted: (task: AgentTask) => void,
  { record, valid, onHeld, ownsDraft, source, update, clearSent }: Form,
) {
  const session = useRpcSession();
  const earlier = useEarlier(draft);
  const [confirm, setConfirm] = useState<string>();
  if (confirm !== undefined && confirm !== draft.past?.task) setConfirm(undefined);
  const qc = useQueryClient();
  const projects = useProjectData();
  const profiles = useRpcQuery("agents.profiles", {});
  const create = useRpcMutation("agents.start");
  const { kind } = draft;
  const rules = inProject(kind);
  const project = projects.data?.items.find((p) => p.id === draft.projectId);
  // Only a list that was read can say so.
  const removed = !!projects.data && !projects.isError && !project;
  const profile = toolOf(profiles.data?.items ?? [], draft, projects.data?.items ?? []);
  const expected = profile?.hooks === "none" ? `registered:${profile.id}` : profile?.hooks;
  const changedTool = !!draft.past && !!profile && !!earlier.chat && expected !== earlier.chat.tool;
  const target = `${kind}:${draft.projectId}`;
  const trust = useProjectTrust(target);
  const ask = useAskFirst();
  const terminalUnavailable = !!(draft.handover && profile && !draft.sent && !terminalTakesPrompt(profile, draft.kind));
  const way = useStartMode(profile, draft, terminalUnavailable);
  const projectId = !rules && !draft.sent && removed ? null : draft.projectId;
  const refreshing = session.restoring || profiles.isFetching;
  const receiver = useReceiver({ ...draft, projectId }, profile, project, way, update, refreshing);
  const mounted = useRef(true);
  const current = useRef(target);
  current.current = target;
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const inFlight = useRef(false);
  const [submitting, setSubmitting] = useState(false);
  // A request that may have arrived is sent again also when its project was removed since.
  const again = removed && !!draft.sent;
  const placed = draft.past
    ? !!source.data && !source.error && source.data.profile === profile?.id
    : rules
      ? (!!project && !projects.isError) || again
      : kind !== "directory" || draft.path !== "";
  const ready =
    (!draft.handover ||
      (receiver.agreed &&
        !refreshing &&
        !!draft.prompt.trim() &&
        !receiver.tooLong &&
        !way.asking &&
        !receiver.checking)) &&
    !changedTool &&
    (!draft.past || !!earlier.chat) &&
    session.state === "ready" &&
    placed &&
    !!profile &&
    valid &&
    !way.blocked &&
    !profiles.isError;
  const submit = async (alone = false) => {
    if (inFlight.current || !ready || !profile) return;
    const { mode, settings } = way;
    if (way.asking || !mode) return waiting.hold();
    if (((draft.past || draft.handover) && composing()) || !ownsDraft()) return;
    if (draft.past && (draft.past.alone || source.data?.imported) && !alone) return setConfirm(draft.past.task);
    inFlight.current = true;
    setSubmitting(true);
    // What is sent is what is stored, so the same draft sends the same request again. A link to a
    // project the list no longer has is dropped, but not from a request that may have arrived.
    const sent = {
      ...draft,
      profile: profile.id,
      projectId,
    };
    try {
      if (sent.handover && (!(await receiver.check()) || !receiver.matches() || !ownsDraft())) return;
      record({ profile: sent.profile, projectId: sent.projectId });
      // A project removed since cannot be asked about: the daemon finds the task of the request first.
      if (rules && project) {
        const id = sent.projectId!;
        const worktree = sent.kind === "worktree";
        if (
          !(await trust.ensure(
            { id, operation: "create", agentId: null, worktrees: [], worktree },
            sent.handover ? receiver.acceptPath : undefined,
          ))
        )
          return;
        if (!mounted.current || current.current !== target || !isRegisteredProject(qc, id)) return;
      }
      const targetOfStart = startTarget(sent);
      if (targetOfStart.kind === "past" && alone) targetOfStart.alone = true;
      const request = {
        requestId: sent.requestId,
        target: targetOfStart,
        title: sent.title.trim() || null,
        profile: sent.profile,
        prompt: sent.prompt,
        mode,
        ...(settings && { settings }),
      };
      const task = await ask.run(
        "시작",
        (answers) => {
          if (sent.handover && (!receiver.matches() || !ownsDraft())) return Promise.resolve(undefined);
          return sendAs(
            (patch) => record(patch, sent.requestId),
            mode,
            settings,
            () => create.mutateAsync({ ...request, ...answers }),
          );
        },
        sent.kind === "worktree" ? {} : undefined,
      );
      if (!task) return;
      // What was answered on the way (trust, sign-in) is not among it.
      if (!sent.past) {
        rememberProfile(placeOf(sent), sent.profile);
        rememberStart(sent, sent.profile, mode, settings);
      }
      clearSent(sent);
      // A mutation result has no list revision. Cache only its own detail, then
      // refresh the authoritative list without treating refresh failure as create failure.
      qc.setQueryData(["agents.get", { id: task.id }], task);
      for (const queryKey of agentTaskKeys(task.id)) void qc.invalidateQueries({ queryKey }).catch(() => {});
      onStarted(task);
    } catch (error) {
      if (sent.past && error instanceof RpcError) {
        if (error.code === "agents.confirm_alone") {
          create.reset();
          record({ past: { ...sent.past, alone: true } }, sent.requestId);
          setConfirm(sent.past.task);
        }
        if (onHeld && error.code === "agents.conversation_held") {
          const { task } = error.detail as { task: string };
          if (wasDeleted(task)) return;
          if (sent.prompt) putLast(task, sent.prompt, latestDraft(task));
          clearSent(sent);
          useToasts.getState().push({ tone: "info", title: "다른 창에서 먼저 이어서 하고 있어 그 작업을 열었습니다." });
          onHeld(task);
        }
      }
      // The number already made a task with other content. It is kept, so a press without a change
      // cannot start a second one.
      if (error instanceof RpcError && error.code === "agents.request_reused") record({ reused: true }, sent.requestId);
    } finally {
      inFlight.current = false;
      setSubmitting(false);
    }
  };
  const start = () => void submit();
  const waiting = useHeldStart(way, draft, profile?.id, ready, start);
  const question =
    confirm &&
    earlier.chat &&
    createElement(AloneDialog, {
      tool: earlier.chat.tool,
      onAnswer: (yes: boolean) => {
        setConfirm(undefined);
        if (yes) void submit(true);
      },
    });
  const dialogs: ReactNode = createElement(Fragment, null, trust.dialog, ask.dialogs, question);
  return {
    start,
    earlier,
    source,
    receiver,
    terminalUnavailable,
    changedTool,
    offline: session.state !== "ready",
    pending: create.isPending || waiting.held,
    /** While a question about it is open, a refusal is not one yet. */
    refusal: (!ask.asking && create.error) || undefined,
    dialogs,
    projects,
    profiles,
    project,
    profile,
    way,
    ready: ready && !submitting,
    /** The request is on its way: nothing in the form changes, and it stays open. */
    sending: submitting || waiting.held || !!confirm,
    /** A question before the start is open. */
    asking: trust.pending || ask.asking || !!confirm,
    notice: trust.notice,
    /** The refusal says nothing about what the form holds now. */
    forget: create.reset,
    /** Drops a trust check. */
    cancel: trust.cancel,
  };
}
