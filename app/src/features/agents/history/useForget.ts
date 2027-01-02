import { type InfiniteData, type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import type { RpcClient } from "../../../rpc/client";
import type { AgentHistoryPage } from "../../../rpc/gen/rpc";
import { invalidateIfNewer } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { forgetNotices, noticeTasks } from "../../notifications/store";
import { AGENT_KEYS } from "../AgentData";
import { dropFeeds } from "../chat/feed";
import { dropOpened } from "../chat/opened";
import { partTasks, useParts } from "../chat/parts/parts";
import { dropUploads, uploadTasks } from "../chat/parts/upload";
import { dropPlaces, placeTasks } from "../chat/places";
import { useQueueEdits } from "../chat/queueEditing";
import { dropSubmits, submitTasks } from "../chat/submission";
import { forgetSources, materialTaskIds } from "../context/shelf";
import { draftTasks, dropDrafts } from "../detail/drafts";
import { dropSeen, seenTasks } from "../detail/seen";
import { omit } from "../detail/storage";
import { writing } from "../detail/writing";
import { ASKED_AT_ONCE } from "../limits";
import { detached, forgetStart, readStart, useStartDraft } from "../start/startDraft";
import { useAgentsUi } from "../ui";

/** Where this window asks. `gone`: the tasks its questions were already asked again for. */
let session: { client: RpcClient; qc: QueryClient; gone: Set<string> } | undefined;

const readAgain = (qc: QueryClient) =>
  void invalidateIfNewer(qc, [...AGENT_KEYS, ["agents.deleted"], ["agents.cleanup_candidates"]], null);

const taskDetails = ["agents.plan", "agents.outline", "agents.criteria"];
function detailTasks(qc: QueryClient) {
  return qc
    .getQueryCache()
    .getAll()
    .flatMap(({ queryKey: [method, params] }) => {
      if (
        typeof method !== "string" ||
        !params ||
        typeof params !== "object" ||
        !("id" in params) ||
        typeof params.id !== "string"
      )
        return [];
      const pin = method === "agents.pin_detail" && "kind" in params && params.kind === "task";
      return pin || taskDetails.includes(method) ? [params.id] : [];
    });
}

/** Takes away all this window and its storage keep of deleted tasks, and reads the lists again. */
export function forget(ids: string[]): void {
  const tasks = new Set(ids);
  forgetStart(tasks);
  const filled = useAgentsUi.getState().draft;
  if (filled?.past && tasks.has(filled.past.task)) useAgentsUi.setState({ draft: undefined });
  if (!filled?.sent && filled?.context?.origin && tasks.has(filled.context.origin))
    useAgentsUi.setState({ draft: detached({ ...filled, title: filled.title ?? "" }) });
  dropDrafts(tasks);
  dropUploads(ids);
  useParts.getState().forget(ids);
  forgetNotices();
  useQueueEdits.setState(({ edits }) => ({ edits: omit(edits, tasks) }));
  void writing(() => dropSubmits(tasks));
  dropPlaces(tasks);
  dropSeen(tasks);
  dropOpened(tasks);
  useAgentsUi.setState(({ detailTabs }) => ({ detailTabs: omit(detailTabs, tasks) }));
  if (!session) return;
  const { client, qc, gone } = session;
  dropFeeds(client, tasks);
  forgetSources(client, tasks);
  qc.setQueriesData<InfiniteData<AgentHistoryPage>>(
    { queryKey: ["agents.history"] },
    (data) =>
      data && {
        ...data,
        pages: data.pages.map((page) => ({ ...page, items: page.items.filter((row) => !tasks.has(row.id)) })),
      },
  );
  for (const id of tasks) qc.removeQueries({ queryKey: ["agents.get", { id }], type: "inactive" });
  for (const id of tasks) qc.removeQueries({ queryKey: ["agents.conversation", { id }], exact: true });
  for (const id of tasks) {
    // Partial keys cover all pages, tool/user sources and historic versions.
    for (const method of taskDetails) qc.removeQueries({ queryKey: [method, { id }] });
    qc.removeQueries({ queryKey: ["agents.pin_detail", { kind: "task", id }] });
  }
  // The window that deletes hears it twice: from the answer and from the notice.
  if (ids.every((id) => gone.has(id))) return;
  for (const id of ids) gone.add(id);
  readAgain(qc);
}

/**
 * Forgets what was deleted while this window did not hear of it. Only what the daemon says it deleted: a task it does
 * not know may be one of another Devbox.
 */
async function askDeleted(own: NonNullable<typeof session>): Promise<void> {
  const { client } = own;
  const connection = client.welcomeCount;
  const deleted: string[] = [];
  const starts = [readStart(), useStartDraft.getState().draft, useAgentsUi.getState().draft].flatMap(
    (d) => d?.past?.task ?? d?.context?.origin ?? [],
  );
  const kept = [
    ...new Set([
      ...starts,
      ...detailTasks(own.qc),
      ...materialTaskIds(client),
      ...noticeTasks(),
      ...draftTasks(),
      ...partTasks(),
      ...uploadTasks(),
      ...placeTasks(),
      ...submitTasks(),
      ...seenTasks(),
    ]),
  ];
  try {
    for (let at = 0; at < kept.length; at += ASKED_AT_ONCE) {
      const { ids } = await client.call("agents.deleted", { ids: kept.slice(at, at + ASKED_AT_ONCE) });
      if (session !== own || client.state !== "ready" || client.welcomeCount !== connection) return;
      deleted.push(...ids);
    }
    if (deleted.length) forget(deleted);
  } catch {
    // All of it stays. The next connection asks again.
  }
}

/** Follows the deletions of every window. Once in each window. */
export function useForget(): void {
  const rpc = useRpcSession();
  const { client } = rpc;
  const qc = useQueryClient();
  // biome-ignore lint/correctness/useExhaustiveDependencies: `restoring` is a live getter of the session.
  useEffect(() => {
    const own = { client, qc, gone: new Set<string>() };
    session = own;
    const off = client.subscribe(
      "agents.history_deleted",
      (_, { ids }) => forget(ids),
      () => {
        // After a lost connection every query is read again anyway.
        if (!rpc.restoring) readAgain(qc);
        void askDeleted(own);
      },
      { resyncOnSubscribe: true },
    );
    return () => {
      off();
      if (session === own) session = undefined;
    };
  }, [client, qc]);
}
