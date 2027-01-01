import { useQueryClient } from "@tanstack/react-query";
import { createElement, Fragment, type ReactNode, useEffect, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { composing } from "../../../workbench/input";
import { isRegisteredProject, useProjectData } from "../../projects/ProjectData";
import { useProjectTrust } from "../../projects/useProjectTrust";
import { agentTaskKeys } from "../AgentData";
import { useAskFirst } from "../chat/useAskFirst";
import { bytes as contextBytes, formatInstruction, parseContext } from "../context/model";
import { useReferenceReview } from "../context/useReferenceReview";
import { criteriaProblem } from "../criteria/model";
import { useStartCriteria } from "../criteria/useStartCriteria";
import { choiceFor } from "../delegation/pairs";
import { terminalTakesPrompt, useReceiver } from "../handover/ConfirmReceiver";
import { wasDeleted } from "../history/deleted";
import { rememberProfile } from "../lastProfile";
import { AloneDialog } from "../past/AloneDialog";
import { useEarlier } from "../past/CarryOn";
import { gone, placeOf, rememberStart } from "./choices";
import { useHeldStart, useStartMode } from "./ModeField";
import type { StartDraft } from "./startDraft";
import { inProject, startTarget } from "./startPlace";
import { sendAs, toolOf } from "./startSend";
import { refusedTargets, useDraftTargets } from "./useDraftTargets";
import type { useStartForm } from "./useStartForm";

interface Form {
  ownsDraft(): boolean;
  clearSent(sent: StartDraft): void;
  source: ReturnType<typeof useStartForm>["source"];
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
  onStarted: (id: string) => void,
  { record, valid, ownsDraft, source, update, clearSent }: Form,
) {
  const session = useRpcSession();
  const earlier = useEarlier(draft);
  const [confirm, setConfirm] = useState<string>();
  if (confirm !== undefined && confirm !== draft.past?.task) setConfirm(undefined);
  const qc = useQueryClient();
  const projects = useProjectData();
  const profiles = useRpcQuery("agents.profiles", {});
  const create = useRpcMutation("agents.start");
  const criteria = useStartCriteria(onStarted, clearSent);
  const { kind } = draft;
  const rules = inProject(kind);
  const project = projects.data?.items.find((p) => p.id === draft.projectId);
  // Only a list that was read can say so.
  const removed = !!projects.data && !projects.isError && !project;
  const protect = !!(draft.handover || draft.context);
  const blocked = protect ? profiles.data?.handoverBlocked : undefined;
  const tools = profiles.data?.items ?? [];
  const options = blocked ? tools.filter((tool) => !blocked.includes(tool.id)) : tools;
  const excluded = blocked ? tools.filter((tool) => blocked.includes(tool.id)) : [];
  const profile = toolOf(options, draft, projects.data?.items ?? []);
  const expected = profile?.hooks === "none" ? `registered:${profile.id}` : profile?.hooks;
  const changedTool = !!draft.past && !!profile && !!earlier.chat && expected !== earlier.chat.tool;
  const target = `${kind}:${draft.projectId}`;
  const trust = useProjectTrust(target);
  const ask = useAskFirst();
  const reference = useReferenceReview();
  const terminalUnavailable = !!(protect && profile && !draft.sent && !terminalTakesPrompt(profile, draft.kind));
  const way = useStartMode(profile, draft, terminalUnavailable);
  const projectId = !rules && !draft.sent && removed ? null : draft.projectId;
  const refreshing = session.restoring || profiles.isFetching;
  const warning = !!(
    protect &&
    profile &&
    way.mode === "cli" &&
    profiles.data?.terminalFolderWarning?.includes(profile.id)
  );
  const receiver = useReceiver(
    { ...draft, projectId, profile: profile?.id ?? draft.profile },
    profile,
    project,
    way,
    update,
    refreshing,
    warning,
  );
  const [lookupFailed, setLookupFailed] = useState(false);
  const [found, setFound] = useState<{ requestId: string; id: string }>();
  const previousStart = found?.requestId === draft.requestId ? found.id : undefined;
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const inFlight = useRef(false);
  const [submitting, setSubmitting] = useState(false);
  // A lost reply can still be looked up after a project was removed.
  const again = removed && !!draft.sent;
  const canDelegate = !draft.past || (!!source.data && !source.data.imported && !source.data.delegatedBy);
  const delegation = useDraftTargets(draft, profile, way.choice, canDelegate ? way.support : undefined, !!project);
  const reviewed = !delegation.checking && !delegation.wrong;
  const placed = draft.past
    ? !!source.data && !source.error && source.data.profile === profile?.id
    : rules
      ? (!!project && !projects.isError) || again
      : kind !== "directory" || draft.path !== "";
  const ready =
    !previousStart &&
    !criteria.problem &&
    !criteriaProblem(draft.criteria) &&
    !draft.invalidContext &&
    (!draft.context ||
      (!!parseContext(draft.context) &&
        !!draft.prompt.trim() &&
        contextBytes(formatInstruction(draft.prompt, draft.context)) <= 65536)) &&
    (!protect ||
      (receiver.agreed &&
        (!receiver.warning || receiver.confirmed) &&
        !refreshing &&
        !!draft.prompt.trim() &&
        !receiver.tooLong &&
        !way.asking &&
        !receiver.checking)) &&
    !changedTool &&
    (!draft.past || !!earlier.chat) &&
    (reviewed || (!!draft.sent && draft.profile === profile?.id)) &&
    session.state === "ready" &&
    placed &&
    !!profile &&
    valid &&
    !way.blocked &&
    !profiles.isError;
  // Metadata recorded by sendAs does not change the request. The effective values and targets do.
  const intent = JSON.stringify([
    session.generation,
    draft.requestId,
    draft.past,
    draft.handover,
    kind,
    draft.projectId,
    draft.path,
    draft.baseBranch,
    draft.branch,
    draft.title,
    draft.prompt,
    draft.criteria,
    draft.context,
    draft.context && project?.path,
    draft.context && session.client.welcomeCount,
    profile?.id,
    way.mode,
    way.settings,
    delegation.pairs,
  ]);
  const current = useRef(intent);
  current.current = ready && reviewed ? intent : "";
  const submit = async (alone = false) => {
    if (inFlight.current || !ready || !profile) return;
    const { mode, settings } = way;
    if (way.asking || !mode) return waiting.hold();
    if (((draft.past || draft.handover || draft.context) && composing()) || !ownsDraft()) return;
    if (draft.past && (draft.past.alone || source.data?.imported) && !alone) return setConfirm(draft.past.task);
    inFlight.current = true;
    setSubmitting(true);
    setLookupFailed(false);
    // Keep the old request ID and destination through reconciliation.
    const sent = {
      ...draft,
      profile: profile.id,
      projectId,
    };
    try {
      const targetOfStart = startTarget(sent);
      if (targetOfStart.kind === "past" && alone) targetOfStart.alone = true;
      const request = {
        requestId: sent.requestId,
        target: targetOfStart,
        title: sent.title.trim() || null,
        profile: sent.profile,
        prompt: formatInstruction(sent.prompt, sent.context),
        mode,
        ...(protect && { handover: true }),
        ...(warning && { confirmFolderSettings: true }),
        ...(settings && { settings }),
        ...(delegation.pairs && {
          delegation: delegation.pairs.map((pair) => ({ ...choiceFor(pair), confirm: true })),
        }),
      };
      if (sent.sent) {
        let existing;
        try {
          existing = await session.client.call("agents.started", request);
        } catch {
          setLookupFailed(true);
          return;
        }
        if (!mounted.current || !ownsDraft()) return;
        if (existing) {
          if (!existing.same) {
            create.reset();
            record({ reused: true }, sent.requestId);
            setFound({ requestId: sent.requestId, id: existing.id });
            return;
          }
          await criteria.complete(existing.id, sent);
          return;
        }
        if (sent.context?.origin && wasDeleted(sent.context.origin)) {
          record({ sent: undefined, sentSettings: undefined }, sent.requestId);
          return;
        }
        // A lookup needs no new consent. A miss is a new start, subject to current checks.
        if (delegation.pairs && (!reviewed || current.current !== intent)) {
          record({ sent: undefined, sentSettings: undefined }, sent.requestId);
          return;
        }
        if (protect && !receiver.matches()) return;
        if (
          protect &&
          (mode === "cli"
            ? !terminalTakesPrompt(profile, sent.kind)
            : way.support?.state !== "ready" || gone(way.choice, way.support))
        ) {
          record({ sent: undefined, sentSettings: undefined }, sent.requestId);
          return;
        }
      }
      const chosen = { profile: sent.profile, projectId: sent.projectId };
      if (!protect) record(chosen);
      // Persist handover text only after the final mask, including after a trust question.
      if (rules && project) {
        const id = sent.projectId!;
        const worktree = sent.kind === "worktree";
        if (
          !(await trust.ensure(
            { id, operation: "create", agentId: null, worktrees: [], worktree },
            protect ? receiver.acceptPath : undefined,
          ))
        )
          return;
        if (!isRegisteredProject(qc, id)) return;
      }
      if (!mounted.current || current.current !== intent) return;
      const task = await ask.run(
        "시작",
        async (answers) => {
          if (!mounted.current || current.current !== intent) return;
          if (protect) {
            if (!ownsDraft() || !(await receiver.check()) || !receiver.matches() || !ownsDraft()) return;
            record(chosen, sent.requestId);
          }
          if (sent.context) {
            const place =
              sent.kind === "worktree"
                ? `별도 작업 폴더 · ${project?.path ?? sent.projectId}`
                : sent.kind === "project"
                  ? project?.path
                  : sent.kind === "directory"
                    ? sent.path
                    : "Devbox 관리 폴더";
            const agreed = await reference.check({
              context: sent.context,
              text: request.prompt,
              target: {
                tool: profile.label,
                permission: settings?.permission ?? "도구 설정대로",
                model: settings?.model,
                projectId,
                projectName: project?.name,
                place: place ?? "확인 불가",
              },
            });
            if (
              !agreed ||
              !mounted.current ||
              current.current !== intent ||
              !ownsDraft() ||
              composing() ||
              !receiver.matches()
            )
              return;
          }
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
      // A mutation result has no list revision. Cache only its own detail, then
      // refresh the authoritative list without treating refresh failure as create failure.
      qc.setQueryData(["agents.get", { id: task.id }], task);
      for (const queryKey of agentTaskKeys(task.id)) void qc.invalidateQueries({ queryKey }).catch(() => {});
      await criteria.complete(task.id, sent);
    } catch (error) {
      if (sent.past && error instanceof RpcError) {
        if (error.code === "agents.confirm_alone") {
          create.reset();
          record({ past: { ...sent.past, alone: true } }, sent.requestId);
          setConfirm(sent.past.task);
        }
        if (error.code === "agents.conversation_held") {
          const { task } = error.detail as { task: string };
          await criteria.held(task, sent);
        }
      }
      if (error instanceof RpcError && error.code === "agents.pair_invalid" && delegation.pairs)
        record({ delegation: { tool: sent.profile, pairs: refusedTargets(delegation.pairs, error) } }, sent.requestId);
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
  const dialogs: ReactNode = createElement(
    Fragment,
    null,
    trust.dialog,
    ask.dialogs,
    question,
    criteria.problem,
    reference.dialog,
  );
  return {
    start,
    previousStart,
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
    options,
    excluded,
    project,
    profile,
    way,
    delegation,
    canDelegate,
    ready: ready && !submitting,
    /** The request is on its way: nothing in the form changes, and it stays open. */
    sending: submitting || waiting.held || !!confirm || !!criteria.problem,
    /** A question before the start is open. */
    asking: trust.pending || ask.asking || !!confirm,
    notice: lookupFailed && draft.sent ? "시작한 작업을 확인하지 못했습니다. 다시 시도하세요." : trust.notice,
    /** The refusal says nothing about what the form holds now. */
    forget: create.reset,
    /** Drops a trust check. */
    canCancelPreview: !!delegation.pairs && trust.pending && !draft.handover && !draft.past,
    cancel: trust.cancel,
  };
}
