import { hashKey } from "@tanstack/react-query";
import { useParams } from "@tanstack/react-router";
import { type ComponentProps, type ReactNode, useCallback, useLayoutEffect, useSyncExternalStore } from "react";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, EmptyState, ErrorState } from "../../ui";
import { deferredScreen } from "../../ui/deferredScreen";
import { watchInput } from "../../workbench/input";
import { taskQuery } from "./AgentData";
import { useAgentsData, useTaskSource } from "./hooks";

const DetailScreen = deferredScreen(
  "에이전트 작업 상세",
  async () => (await import("./detail/AgentDetail")).AgentDetail,
);
type DetailProps = ComponentProps<typeof DetailScreen>;

function AgentDetail(props: DetailProps) {
  const { View, retry } = DetailScreen.useScreen(true);
  return View ? <View {...props} /> : <LoadingDetail id={props.id} data={props.data} retry={retry} />;
}

// Follow the tab's existing read without adding an observer or starting another request.
function LoadingDetail({ id, data, retry }: Pick<DetailProps, "id" | "data"> & { retry?: () => void }) {
  const session = useRpcSession();
  const cache = session.qc.getQueryCache();
  const { queryKey } = taskQuery(session, id);
  const hash = hashKey(queryKey);
  const subscribe = useCallback(
    (notify: () => void) =>
      cache.subscribe(({ query }) => {
        if (query.queryHash === hash) notify();
      }),
    [cache, hash],
  );
  const cached = useSyncExternalStore(subscribe, () => {
    // The first detail render creates an empty query while this pane is still subscribed.
    const state = session.qc.getQueryState(queryKey);
    return state?.data || state?.error ? state : undefined;
  });
  useTaskSource(id, data.tasks, cached);
  if (retry)
    return (
      <ErrorState
        title="에이전트 작업 상세 화면을 불러오지 못했습니다"
        action={<Button onClick={retry}>다시 시도</Button>}
      />
    );
  return <p role="status">에이전트 작업 상세 화면을 여는 중…</p>;
}

/** A task in a pane of the body. Keyed, so that nothing of one task reaches another. */
export function AgentPane({ id }: { id: string }): ReactNode {
  const data = useAgentsData({ id });
  return <AgentDetail key={id} id={id} data={data} />;
}

export function PopoutAgent() {
  // Shell watches the main window only. A late import must notice typing here even after the field loses focus.
  useLayoutEffect(() => watchInput(window), []);
  const data = useAgentsData();
  const { id } = useParams({ strict: false }) as { id?: string };
  return id ? (
    <AgentDetail key={id} id={id} data={data} popout />
  ) : (
    <EmptyState title="에이전트 작업을 찾을 수 없습니다" />
  );
}
