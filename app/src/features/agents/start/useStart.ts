import { useQueryClient } from "@tanstack/react-query";
import { createElement, Fragment, type ReactNode, useEffect, useRef } from "react";
import { RpcError } from "../../../rpc/client";
import { useRpcMutation, useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { isRegisteredProject, useProjectData } from "../../projects/ProjectData";
import { useProjectTrust } from "../../projects/useProjectTrust";
import { agentTaskKeys } from "../AgentData";
import { useAskFirst } from "../chat/useAskFirst";
import { rememberProfile } from "../lastProfile";
import type { AgentTask } from "../model";
import { placeOf, rememberChoice, startedWith } from "./choices";
import { useHeldStart, useStartMode } from "./ModeField";
import { type StartDraft, useStartDraft } from "./startDraft";
import { inProject, startTarget } from "./startPlace";
import { sendAs, toolOf } from "./startSend";
import type { useStartForm } from "./useStartForm";

interface Form {
  record: ReturnType<typeof useStartForm>["record"];
  /** Whether what was written in the form can be sent. */
  valid: boolean;
}

/**
 * The only way a new task starts. The tool, the way and the values it gives the form to show are the
 * ones it sends.
 */
export function useStart(draft: StartDraft, onStarted: (task: AgentTask) => void, { record, valid }: Form) {
  const session = useRpcSession();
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
  const target = `${kind}:${draft.projectId}`;
  const trust = useProjectTrust(target);
  const ask = useAskFirst();
  const way = useStartMode(profile, draft);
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
  // A request that may have arrived is sent again also when its project was removed since.
  const again = removed && !!draft.sent;
  const placed = rules ? (!!project && !projects.isError) || again : kind !== "directory" || draft.path !== "";
  const ready = session.state === "ready" && placed && !!profile && valid && !way.blocked && !profiles.isError;
  const submit = async () => {
    if (inFlight.current || !ready || !profile) return;
    const { mode, settings } = way;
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
        ...(settings && { settings }),
      };
      const task = await ask.run(
        "시작",
        (answers) => sendAs(record, mode, settings, () => create.mutateAsync({ ...request, ...answers })),
        sent.kind === "worktree" ? {} : undefined,
      );
      if (!task) return;
      // What was answered on the way (trust, sign-in) is not among it.
      rememberProfile(placeOf(sent), sent.profile);
      rememberChoice(placeOf(sent), sent.profile, startedWith(sent, sent.profile, mode, settings));
      useStartDraft.getState().clear();
      // A mutation result has no list revision. Cache only its own detail, then
      // refresh the authoritative list without treating refresh failure as create failure.
      qc.setQueryData(["agents.get", { id: task.id }], task);
      for (const queryKey of agentTaskKeys(task.id)) void qc.invalidateQueries({ queryKey }).catch(() => {});
      onStarted(task);
    } catch (error) {
      // The number already made a task with other content. It is kept, so a press without a change
      // cannot start a second one.
      if (error instanceof RpcError && error.code === "agents.request_reused") record({ reused: true }, sent.requestId);
    } finally {
      inFlight.current = false;
    }
  };
  const start = () => void submit();
  const waiting = useHeldStart(way, draft, profile?.id, ready, start);
  const dialogs: ReactNode = createElement(Fragment, null, trust.dialog, ask.dialogs);
  return {
    start,
    pending: create.isPending || waiting.held,
    /** While a question about it is open, a refusal is not one yet. */
    refusal: (!ask.asking && create.error) || undefined,
    dialogs,
    projects,
    profiles,
    project,
    profile,
    way,
    ready,
    /** The request is on its way: nothing in the form changes, and it stays open. */
    sending: create.isPending,
    /** A question before the start is open. */
    asking: trust.pending || ask.asking,
    notice: trust.notice,
    /** The refusal says nothing about what the form holds now. */
    forget: create.reset,
    /** Drops a trust check. */
    cancel: trust.cancel,
  };
}
