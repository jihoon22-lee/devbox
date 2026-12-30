import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { compareRev } from "../../rpc/query";
import { useRpc } from "../../rpc/RpcProvider";
import { useLayout } from "../../shell/layout";
import { useNativeRuntime } from "../../shell/nativeRuntime";
import { useStartSource } from "../../shell/startSource";
import { Button, EmptyState, ErrorState } from "../../ui";
import { startedHere } from "../../workbench/input";
import { interrupted } from "../../workbench/open";
import { useCurrentProject } from "../projects/store";
import { ensureBottomSession, projectKey, readBottomSession, rememberBottomSession } from "./bottomSession";
import { useCreateRecovery } from "./CreateRecovery";
import { TerminalView } from "./deferredTerminal";
import { ShellElsewhere } from "./ShellElsewhere";
import { useShellPlace } from "./shown";
import { demoteBottom } from "./shownPlaces";
import { type NewSession, useSessions } from "./useSessions";

/** Everything and unlinked share the one shell that belongs to no project. */
const bottomKey = (projectId: string | null) => (projectId ? projectKey(projectId) : "none");

/** The last press of the bottom terminal's shortcut that was acted on. A panel drawn again does not repeat it. */
let pressed = 0;
/** Where the user was at the newest press: its shell may be ready long after. */
let seen: { press: number; stayed(): boolean } | undefined;
/** For tests. */
export const forgetBottomPress = () => {
  pressed = 0;
  seen = undefined;
};
const hold = (press: number) => {
  const untouched = startedHere();
  // The press can outlive a pane. Do not retain its detached editor.
  const origin = new WeakRef(document.activeElement ?? document.body);
  seen = {
    press,
    stayed() {
      const from = origin.deref();
      const at = document.activeElement;
      // A click within the same pane or outside all panes gives no new pane ID.
      // Removing [여기서 보기] or the old shell itself leaves focus on the page.
      return untouched() && (at === from || (at === document.body && !from?.isConnected));
    },
  };
};
const mayFocus = () => !interrupted() && (seen?.stayed() ?? true);

/**
 * The focus the bottom shell asks for: only for a new press of the shortcut, or [여기서 보기]. A press
 * while a pane shows the shell takes it here. Attaching again by itself asks for none. A press that
 * found the panel in error or ended is over: only while the shell is being prepared does it wait.
 */
function useBottomFocus(shown: string | undefined, failed: boolean, place: ReturnType<typeof useShellPlace>) {
  const bottomFocus = useNativeRuntime((state) => state.bottomFocus);
  const [asked, setAsked] = useState<number>();
  const wasHere = useRef(false);
  useLayoutEffect(() => {
    const here = !!shown && place.here;
    if (bottomFocus !== pressed && bottomFocus !== seen?.press) hold(bottomFocus);
    if ((shown || failed) && bottomFocus !== pressed) {
      pressed = bottomFocus;
      if (!shown) return;
      place.take();
      setAsked(bottomFocus);
    } else if (wasHere.current && !here) setAsked(undefined);
    wasHere.current = here;
  });
  const takeHere = () => {
    hold(bottomFocus);
    place.take();
    setAsked(bottomFocus);
  };
  return { asked, takeHere };
}

export function BottomTerminal() {
  const projectId = useCurrentProject((state) => state.id) ?? null;
  return (
    <div data-start-area="bottom" style={{ display: "contents" }}>
      <ProjectBottomTerminal key={bottomKey(projectId)} projectId={projectId} />
    </div>
  );
}
function ProjectBottomTerminal({ projectId }: { projectId: string | null }) {
  const recovery = useCreateRecovery({ bottom: true });
  const client = useRpc();
  const project = bottomKey(projectId);
  const list = useSessions();
  const params = useMemo<NewSession>(
    () => ({
      projectId,
      cwd: null,
      title: "하단",
      command: null,
      attachZellij: null,
    }),
    [projectId],
  );
  const actions = useRef(recovery);
  actions.current = recovery;
  const [attempt, setAttempt] = useState<Promise<string>>();
  const retry = useRef(false);
  const [id, setId] = useState(() => readBottomSession(client, project));
  const [error, setError] = useState(false);
  const [ended, setEnded] = useState(false);
  const [prepared, setPrepared] = useState(false);
  const restoring = useLayout((state) => state.restoreBottom);
  const [requested, request] = useState(false);
  const attachOnly = restoring && !requested;
  const snapshot = useRef(list);
  const createdRev = useRef<string | undefined>(undefined);
  const confirmed = useRef<string | undefined>(undefined);
  snapshot.current = list;
  const canPrepare =
    client.state === "ready" && list.isFetchedAfterMount && !!list.data && !list.isError && !list.isFetching;
  useEffect(() => {
    if (!canPrepare || prepared || ended || error || attempt) return;
    setPrepared(false);
    const remembered = readBottomSession(client, project);
    if (remembered && snapshot.current.items.some((session) => session.id === remembered && session.alive)) {
      confirmed.current = remembered;
      setId(remembered);
      setPrepared(true);
      return;
    }
    if (attachOnly) return;
    if (!retry.current && actions.current.uncertain(params)) {
      setError(true);
      return;
    }
    retry.current = false;
    createdRev.current = snapshot.current.data?.rev;
    setAttempt(ensureBottomSession(client, project, async () => (await actions.current.create(params)).id));
  }, [client, project, params, canPrepare, prepared, ended, error, attachOnly, attempt]);
  // A poll or reconnect can change the list before the attempt settles. Keep observing the
  // same promise until the user explicitly requests another attempt.
  useEffect(() => {
    if (!attempt) return;
    let disposed = false;
    void attempt
      .then((created) => {
        if (!disposed) {
          setId(created);
          setPrepared(true);
        }
      })
      .catch(() => {
        if (!disposed) setError(true);
      });
    return () => {
      disposed = true;
    };
  }, [attempt]);
  useEffect(() => {
    if (!prepared || !id || !list.data || list.isError || list.isFetching) return;
    const session = list.items.find((item) => item.id === id);
    if (session?.alive) {
      confirmed.current = id;
      return;
    }
    if (
      confirmed.current === id ||
      session ||
      (createdRev.current && compareRev(list.data.rev, createdRev.current) > 0)
    ) {
      rememberBottomSession(client, project);
      setId(undefined);
      setEnded(true);
    }
  }, [client, project, prepared, id, list.data, list.items, list.isError, list.isFetching]);
  const retryCreate = () => {
    setAttempt(undefined);
    retry.current = true;
    request(true);
    setError(false);
    setEnded(false);
    setPrepared(false);
    setId(undefined);
  };
  const shown = prepared && !ended && !error && !list.isError ? id : undefined;
  useStartSource("bottom", shown ? { kind: "terminal", id: shown } : undefined);
  const place = useShellPlace(shown, "bottom", attachOnly);
  const { asked, takeHere } = useBottomFocus(shown, list.isError || error || ended, place);
  // A panel in error holds no place, and takes nothing back by recovering.
  useLayoutEffect(() => {
    if (list.isError) demoteBottom();
  }, [list.isError]);
  if (recovery.dialog) return recovery.dialog;
  if (list.isError)
    return (
      <ErrorState
        title="하단 터미널 목록을 불러오지 못했습니다"
        action={<Button onClick={() => void list.refetch()}>다시 시도</Button>}
      />
    );
  if (error || ended)
    return (
      <ErrorState
        title={
          ended
            ? "하단 터미널이 끝났습니다"
            : recovery.uncertain(params)
              ? "하단 터미널이 열렸는지 확인하지 못했습니다. 다시 시도를 누르면 이전 요청을 확인합니다."
              : "하단 터미널을 만들지 못했습니다"
        }
        action={
          <Button disabled={client.state !== "ready"} onClick={retryCreate}>
            다시 시도
          </Button>
        }
      />
    );
  if (id && prepared && place.elsewhere) return <ShellElsewhere at={place.elsewhere} from="bottom" onTake={takeHere} />;
  if (id && prepared)
    return !place.here ? null : (
      <TerminalView
        focusRequest={asked}
        mayFocus={mayFocus}
        id={id}
        onClose={() => {
          rememberBottomSession(client, project);
          setId(undefined);
          setEnded(true);
        }}
      />
    );
  // The cached list may predate this panel; only a fetch made since it appeared can say a shell is missing.
  if (attachOnly && list.isFetchedAfterMount && list.data && !list.items.some((row) => row.alive && row.id === id))
    return (
      <EmptyState
        title="다시 연결할 하단 터미널이 없습니다"
        action={<Button onClick={retryCreate}>새 하단 터미널 열기</Button>}
      />
    );
  return <EmptyState title="터미널을 준비하고 있습니다" />;
}
