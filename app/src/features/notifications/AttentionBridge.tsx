import { useEffect, useRef } from "react";
import type { RpcClient } from "../../rpc/client";
import type { Methods, Notification, NotificationReason, ToolProfile } from "../../rpc/gen/rpc";
import { useRpcQuery } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { useNativeRuntime } from "../../shell/nativeRuntime";
import { isPaneVisible } from "../../workbench/open";
import { targetKey } from "../../workbench/target";
import { useActivityHealth } from "../activity/useActivityStatus";
import { useAgentData } from "../agents/AgentData";
import { wasDeleted } from "../agents/history/deleted";
import { deferredEvent } from "../agents/inbox";
import { STATE_LABEL, taskFolder, toolLabel } from "../agents/model";
import { useOptionalProjectData } from "../projects/ProjectData";
import { ownerOf } from "../runs/owner";
import { missedChats } from "./missedChats";
import { nativeAttention, nativeBadge, type RunNavigation } from "./native";
import { compareOccurrence, type Occurrence } from "./noticeIdentity";
import { NOTICE_LIMIT, type Notice, type NoticeInput, PENDING_SCHEDULE_LIMIT, useNotifications } from "./store";

const runReason: Record<NotificationReason, string> = {
  startLimit: "서비스 재시작 한도 초과",
  schedule_failed: "예약 실행 실패",
  schedule_trust_required: "예약 실행 승인 필요",
  folderChanged: "폴더가 없거나 바뀌어 서비스를 시작하지 않음",
};
// Keep replay identity after clear for up to two full rounds in this RPC session.
const seenRunEvents = new WeakMap<RpcClient, Map<string, number>>();
function rememberRun(seen: Map<string, number>, key: string, generation: number) {
  if (seen.has(key)) return false;
  seen.set(key, generation);
  if (seen.size > PENDING_SCHEDULE_LIMIT * 2) seen.delete(seen.keys().next().value!);
  return true;
}
function deliverRunEvents(seen: Map<string, number>, events: Notification[], atStart?: ReadonlySet<string>) {
  const store = useNotifications.getState();
  const batch = [];
  for (const event of events) {
    // A manual restart or a later approval episode can reuse the run or task ID.
    const key = `run:${event.id}`;
    if (!rememberRun(seen, key, store.clearGeneration)) continue;
    const owner = ownerOf(event);
    const target: RunNavigation = {
      to: "/runs",
      search: {
        ...(owner.kind === "project" ? { projectId: owner.id } : { owner: "personal" }),
        ...(event.runId ? { runId: event.runId } : {}),
        ...(event.task ? { task: event.task } : {}),
      },
    };
    // Nobody approves a personal schedule: saving it again is what lets it run.
    const title =
      owner.kind === "personal" && event.reason === "schedule_trust_required"
        ? "내용이 바뀐 예약을 실행하지 않음"
        : runReason[event.reason];
    const body = event.task ?? event.runId ?? "실행 설정을 확인하세요.";
    const scheduleApproval = event.reason === "schedule_trust_required";
    batch.push({ key, id: event.id, kind: "run" as const, title, body, target, scheduleApproval });
  }
  const snapshot = atStart && { ids: events.map(({ id }) => id), atStart, seen };
  for (const { id, title, body, target } of store.pushOnceBatch(batch, snapshot)) {
    void nativeAttention({ id, title, body, visible: false, target });
  }
}

function useRunNotifications(client: RpcClient) {
  // Fetch only after subscription ACK or resync. Never replay cached results on mount.
  const { refetch } = useRpcQuery("runtime.pending_schedule_notices", {}, { enabled: false });
  useEffect(() => {
    // Hydrated notices can be cleared or evicted before the first response arrives.
    const seen = seenRunEvents.get(client) ?? new Map<string, number>();
    seenRunEvents.set(client, seen);
    const { items, scheduleReceipts, pendingScheduleIds, clearGeneration } = useNotifications.getState();
    for (const item of items) if (item.kind === "run") rememberRun(seen, item.key, clearGeneration);
    for (const id of scheduleReceipts) rememberRun(seen, `run:${id}`, clearGeneration);
    for (const id of pendingScheduleIds) rememberRun(seen, `run:${id}`, clearGeneration);
    let disposed = false;
    let fetching = false;
    let queuedFor: number | undefined;
    async function refresh() {
      if (disposed || client.state !== "ready") return;
      if (fetching) {
        // A gap while reading invalidates the response. Coalesce gaps into one fresh read.
        queuedFor = client.welcomeCount;
        return;
      }
      fetching = true;
      do {
        queuedFor = undefined;
        const connection = client.welcomeCount;
        const atStart = new Set(useNotifications.getState().pendingScheduleIds);
        const result = await refetch();
        if (disposed || client.state !== "ready") break;
        if (queuedFor === undefined && connection === client.welcomeCount && result.isSuccess) {
          deliverRunEvents(
            seen,
            result.data.items.filter((item) => item.reason === "schedule_trust_required"),
            atStart,
          );
        }
      } while (queuedFor === client.welcomeCount);
      fetching = false;
    }
    const off = client.subscribe("notify.raised", (_revision, event) => deliverRunEvents(seen, [event]), refresh, {
      resyncOnSubscribe: true,
    });
    return () => {
      disposed = true;
      off();
    };
  }, [client, refetch]);
}

type SeenAttention =
  | { stamp: Occurrence; awaitingLive?: Occurrence; otherFormat?: Occurrence }
  | { received: number; message: string };
const seenAttentionEvents = new WeakMap<object, Map<string, SeenAttention>>();
function attentionMap(client: object) {
  let map = seenAttentionEvents.get(client);
  if (!map) {
    map = new Map();
    seenAttentionEvents.set(client, map);
  }
  return map;
}
// Return true only for the first live delivery of an unread occurrence.
function recordAttention(
  client: object,
  id: string,
  source: "live" | { batch: NoticeInput[] },
  { atMs, seq, message, request }: { atMs?: number; seq?: number; message: string; request?: number },
  title: string,
  body: string,
) {
  if (wasDeleted(id)) return false;
  const key = `agent:${id}`;
  const seen = attentionMap(client);
  const store = useNotifications.getState();
  const safeSeq = seq !== undefined && Number.isSafeInteger(seq) && seq >= 0 ? seq : undefined;
  const stamp = atMs === undefined ? undefined : { atMs, seq: safeSeq };
  if (!stamp) {
    // Older daemons do not carry occurrence time on live events.
    seen.set(id, { received: Date.now(), message });
  } else {
    const previous = seen.get(id);
    const saved = previous === undefined ? store.items.find((item) => item.key === key) : undefined;
    const known = previous && "stamp" in previous ? previous : undefined;
    const latest =
      known?.stamp ??
      saved?.attention ??
      (previous === undefined ? store.receipts.find((item) => item.key === key)?.attention : undefined);
    const switching = latest && (stamp.seq === undefined) !== (latest.seq === undefined);
    if (latest) {
      const order = compareOccurrence(stamp, latest);
      // Keep one stamp per format across clock changes. The original snapshot can still await its live prompt.
      const prior = switching ? known?.otherFormat : undefined;
      if (prior && prior !== known?.awaitingLive && compareOccurrence(stamp, prior) <= 0) return false;
      if (order <= 0) {
        const current = known ?? { stamp: latest };
        // A time-only match is ambiguous. Keep both stamps on this client without rewriting the receipt.
        if (order === 0 && switching) {
          current.stamp = stamp.seq !== undefined ? stamp : latest;
          current.otherFormat = stamp.seq === undefined ? stamp : latest;
          if (current.awaitingLive) current.awaitingLive = current.otherFormat;
        }
        if (!known) seen.set(id, current);
        if (order < 0 || source !== "live" || !current.awaitingLive) return false;
        // pi trust prompts are announced after a delay. The list may already show the notice.
        current.awaitingLive = undefined;
        return store.items.some(
          (item) => item.key === key && !item.read && item.attention && compareOccurrence(stamp, item.attention) === 0,
        );
      }
    }
    // A matching legacy receipt can only identify the first snapshot. Then use daemon order.
    const legacy =
      previous && "received" in previous
        ? previous.message === message && stamp.atMs <= previous.received
        : saved && !latest && saved.title === title && saved.body === body && stamp.atMs <= saved.atMs;
    seen.set(id, {
      stamp,
      awaitingLive: !legacy && source !== "live" ? stamp : undefined,
      otherFormat: switching ? latest : known?.otherFormat,
    });
    if (legacy) return false;
  }
  const notice: NoticeInput = {
    key,
    id,
    kind: "agent",
    title,
    body,
    attention: stamp,
    request,
    target: { to: "/agents", search: { id, view: "list" } },
  };
  if (source === "live") store.push(notice);
  else source.batch.push(notice);
  return source === "live";
}
/**
 * True when the daemon wrote the message with the tool's own name in front ("opencode 승인 요청",
 * "pi가 …"). The family comes from the profile's hooks; a missing profile entry falls back to the id.
 */
function startsWithPluginFamily(message: string, family: string | undefined) {
  if (family !== "opencode" && family !== "pi") return false;
  return message.startsWith(family) && !/[A-Za-z0-9-]/.test(message.charAt(family.length));
}
/** "프로젝트 또는 폴더 · 도구 — " from the caches or event fallback. opencode and pi messages already start with their tool name. */
function bodyPrefix(
  profileId: string | undefined,
  message: string,
  project: string | undefined,
  profiles: ToolProfile[] | undefined,
) {
  if (!profileId && !project) return "";
  const family = profileId ? (profiles?.find((p) => p.id === profileId)?.hooks ?? profileId) : undefined;
  const tool = profileId && !startsWithPluginFamily(message, family) ? toolLabel(profiles, profileId) : undefined;
  const parts = [project, tool].filter((part): part is string => !!part);
  return parts.length ? `${parts.join(" · ")} — ` : "";
}
type PendingName = {
  stamp: Occurrence;
  projectId: string | null;
  profile: string;
  place?: string;
  prefix: string;
};
/** Shell mounts this only for the main host, regardless of route changes. */
export function AttentionBridge() {
  const { client, qc, state } = useRpcSession();
  const data = useAgentData();
  const projectsPending = useOptionalProjectData()?.isPending;
  const namesPending = data.profiles.isPending || projectsPending;
  const pendingNames = useRef(new Map<string, PendingName>());
  useRunNotifications(client);
  const system = useRpcQuery("system.info", {});
  const home = system.data?.homeDir;
  useActivityHealth();
  useEffect(
    () =>
      client.subscribe(
        "notes.rename_incomplete",
        (_revision, event) => {
          useNotifications.getState().pushOnce({
            key: `notes:rename:${event.opId}`,
            kind: "error",
            title: `링크를 고치지 못한 노트 ${event.count}개`,
            body: "고치지 못한 노트를 확인하고 다시 시도하세요.",
            target: { to: "/notes", search: { rename: event.opId } },
          });
        },
        () => {},
      ),
    [client],
  );
  useEffect(
    () =>
      client.subscribe(
        "agents.attention",
        (_revision, event) => {
          const list = qc.getQueryData<Methods["agents.list"]["result"]>(["agents.list", { includeClosedHours: 24 }]);
          const task = list?.items.find((item) => item.id === event.id);
          const deferred = (
            list?.inbox ??
            qc.getQueryData<Methods["agents.attention"]["result"]>(["agents.attention", { includeClosedHours: null }])
              ?.items
          )?.find((row) => row.id === event.id);
          if (event.kind === "standby" || event.kind === "estimatedIdle" || deferredEvent(deferred, event, Date.now()))
            return;
          const projectId = task?.projectId ?? event.projectId ?? undefined;
          const profileId = task?.profile ?? event.profile ?? undefined;
          const project = projectId
            ? qc
                .getQueryData<Methods["projects.list"]["result"]>(["projects.list", {}])
                ?.items.find((item) => item.id === projectId)?.name
            : undefined;
          const homeDir = qc.getQueryData<Methods["system.info"]["result"]>(["system.info", {}])?.homeDir;
          const place = project ?? (task && taskFolder(task, homeDir));
          const profiles = qc.getQueryData<Methods["agents.profiles"]["result"]>(["agents.profiles", {}]);
          const body = `${bodyPrefix(profileId, event.message, place, profiles?.items)}${event.message}`;
          const title = `${task?.title ?? event.title ?? "에이전트 작업"} · ${event.kind === "output" ? "입력 대기 추정" : event.kind === "failed" ? "실패" : event.kind === "input" ? "입력 대기" : STATE_LABEL[event.state]}`;
          if (!recordAttention(client, event.id, "live", event, title, body)) return;
          const idleSnoozed =
            (event.kind === "idle" || (!event.kind && event.state === "idle")) &&
            useNotifications.getState().idleSnoozeUntilMs > Date.now();
          if (!idleSnoozed)
            void nativeAttention({
              id: event.id,
              title,
              body,
              visible: !!task && isPaneVisible(targetKey({ kind: "agent", id: event.id })),
            });
        },
        () => {
          void qc.invalidateQueries({ queryKey: ["agents.list", { includeClosedHours: 24 }] });
          void qc.invalidateQueries({ queryKey: ["agents.attention"] });
        },
      ),
    [client, qc],
  );
  // Catch up attention items entered while disconnected or before mount (1:CB-07).
  useEffect(() => {
    if (state !== "ready" || !data.list.data) return;
    // A folder task's notice is written once, so it waits for the home folder that shortens its path.
    if (system.isPending && data.tasks.some((task) => taskFolder(task))) return;
    const projects = qc.getQueryData<Methods["projects.list"]["result"]>(["projects.list", {}]);
    const profiles =
      data.profiles.data ?? qc.getQueryData<Methods["agents.profiles"]["result"]>(["agents.profiles", {}]);
    // The first list may beat either name lookup. Keep delivery order and read state even if
    // a task changes or disappears before those requests finish. Never replay a live event.
    const pending = pendingNames.current;
    const refreshBody = (item: Notice) => {
      const name = pending.get(item.key);
      if (
        !name ||
        item.kind !== "agent" ||
        !item.attention ||
        name.stamp.atMs !== item.attention.atMs ||
        name.stamp.seq !== item.attention.seq ||
        !item.body.startsWith(name.prefix)
      )
        return item.body;
      const message = item.body.slice(name.prefix.length);
      const place = projects?.items.find((project) => project.id === name.projectId)?.name ?? name.place;
      return `${bodyPrefix(name.profile, message, place, profiles?.items)}${message}`;
    };
    // Compare the entire snapshot against the same read history. Input order is by task ID.
    const batch: NoticeInput[] = [];
    const waiting = data.tasks.flatMap((task) =>
      task.attention?.kind !== "standby" &&
      task.attention?.kind !== "estimatedIdle" &&
      !task.inbox?.untilMs &&
      task.inbox?.unread !== false &&
      (task.state === "waiting" || task.state === "idle" || task.state === "failed") &&
      task.attention &&
      (!data.list.data?.inbox || task.attention.kind !== "idle" || task.inbox?.atMs === task.attention.atMs)
        ? [{ task, attention: task.attention }]
        : [],
    );
    waiting.sort((a, b) => b.attention.atMs - a.attention.atMs);
    for (const { task, attention } of waiting.slice(0, NOTICE_LIMIT)) {
      const place = projects?.items.find((item) => item.id === task.projectId)?.name ?? taskFolder(task, home);
      const prefix = bodyPrefix(task.profile, attention.message, place, profiles?.items);
      const title = `${task.title} · ${attention.kind === "output" ? "입력 대기 추정" : attention.kind === "failed" ? "실패" : attention.kind === "input" || task.inbox?.kind === "request" ? "입력 대기" : STATE_LABEL[task.state]}`;
      const index = batch.length;
      recordAttention(client, task.id, { batch }, attention, title, prefix + attention.message);
      const added = batch[index];
      if (added?.attention && namesPending) {
        const { projectId, profile } = task;
        pending.set(added.key, { stamp: added.attention, projectId, profile, place, prefix });
      }
    }
    const store = useNotifications.getState();
    const refresh = !namesPending && pending.size && store.items.some((item) => refreshBody(item) !== item.body);
    store.pushBatch(batch, refresh ? refreshBody : undefined);
    if (!namesPending) pending.clear();
    else if (pending.size > NOTICE_LIMIT) {
      const kept = new Set(useNotifications.getState().items.map((item) => item.key));
      for (const key of pending.keys()) if (!kept.has(key)) pending.delete(key);
    }
    // A conversation's daemon may have died before it could tell, or the turn ended while this window was away.
    for (const notice of missedChats(client.welcomeCount > 1, batch, data.tasks)) {
      const id = notice.id!;
      const snoozed =
        data.tasks.some(
          (task) => task.id === id && task.attention?.kind === "idle" && task.inbox?.kind !== "request",
        ) && useNotifications.getState().idleSnoozeUntilMs > Date.now();
      if (!snoozed)
        void nativeAttention({
          id,
          title: notice.title,
          body: notice.body,
          visible: isPaneVisible(targetKey({ kind: "agent", id })),
        });
      // Told (or put off) here: the same occurrence arriving live makes no second notice.
      const seen = attentionMap(client).get(id);
      if (seen && "stamp" in seen) seen.awaitingLive = undefined;
    }
  }, [client, qc, state, data.list.data, data.tasks, data.profiles.data, namesPending, system.isPending, home]);
  const hasList = !!data.list.data;
  useEffect(() => {
    if (hasList) return;
    // Connecting and fetching can both render an empty placeholder. Clear the
    // native badge once, keeping the last known open count for the exit check.
    nativeBadge(0, 0);
    useNativeRuntime.setState({ snapshotCurrent: false });
  }, [hasList]);
  useEffect(() => {
    if (!data.list.data) return;
    const openTasks = data.tasks.filter((item) => item.state !== "closed").length;
    nativeBadge(data.attention, openTasks);
    useNativeRuntime.setState({
      snapshotCurrent: state === "ready" && !data.list.isFetching && !data.list.isError,
      openTasks,
    });
  }, [data.attention, data.tasks, data.list.data, data.list.isFetching, data.list.isError, state]);
  useEffect(
    () => () => {
      nativeBadge(0, 0);
      useNativeRuntime.setState({ snapshotCurrent: false });
    },
    [],
  );
  return null;
}
