import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import type { StartSource } from "../../../shell/startSource";
import { scopeOf, useCurrentProject } from "../../projects/store";
import { useParts, wasDeleted } from "../chat/parts/parts";
import { forNewTask } from "../criteria/model";
import type { AgentDraft } from "../ui";
import {
  acceptStoredStart,
  detached,
  forgetStart,
  onStartDetached,
  readStart,
  type StartDraft,
  sameStart,
  saveStart,
  startOrigin,
  useStartDraft,
} from "./startDraft";
import { defaultPlace, placeWithoutShell, unknownFolder } from "./startPlace";

export interface Opening {
  stored?: StartDraft;
  base?: StartDraft;
  filled?: AgentDraft;
  source: StartSource | null;
}

const ASKING = "셸의 폴더를 확인하는 중…";

/** A stored draft as it was, else the filled fields over the first place. */
function firstDraft({ stored, filled, source }: Opening) {
  if (stored) return { draft: stored, ask: false };
  const scope = scopeOf(useCurrentProject.getState());
  const ask = !filled?.kind && source?.kind === "terminal";
  const draft: StartDraft = {
    requestId: crypto.randomUUID(),
    ...(source?.kind === "terminal" ? unknownFolder(scope) : placeWithoutShell(source, scope)),
    profile: null,
    title: "",
    baseBranch: "",
    branch: null,
    ...(filled?.kind ? { path: "", projectId: null } : {}),
    ...filled,
    ...(filled?.criteria && { criteria: forNewTask(filled.criteria) }),
    ...(filled?.mode ? { modeFilled: true } : {}),
    prompt: filled?.prompt ?? "",
  };
  return { draft, ask };
}

/** The form's fields. Only what the user changes is stored, so opening and closing leaves nothing. */
export function useStartForm(opening: Opening, replacing: boolean) {
  const { client, state } = useRpcSession();
  const [initial] = useState(() => firstDraft(opening));
  const [draft, setDraft] = useState(initial.draft);
  const [problem, setProblem] = useState(initial.ask ? ASKING : "");
  const latest = useRef(draft);
  const stored = useRef(!!opening.stored);
  const base = useRef(opening.base);
  const [conflict, setConflict] = useState<StartDraft>();
  const id = startOrigin(draft) ?? "";
  const deleted = useParts(() => !!id && wasDeleted(id));
  const source = useRpcQuery("agents.get", { id }, { enabled: !!draft.past && !!id && !deleted });
  const gone = deleted || source.error?.code === "agents.not_found" || source.error?.code === "agents.task_deleted";
  const ownsDraft = (ask = true) => {
    const origin = startOrigin(latest.current);
    if (origin && wasDeleted(origin)) return false;
    const saved = readStart();
    if (!saved || sameStart(saved, base.current)) return true;
    if (ask) setConflict(saved);
    return false;
  };
  const revision = useRef(0);
  const openedAt = revision.current;
  const clearSent = (sent: StartDraft) => {
    if (openedAt === revision.current && sent.requestId === latest.current.requestId && ownsDraft(false))
      useStartDraft.getState().clear();
  };
  const cancelHandover = () => {
    const saved = useStartDraft.getState().draft;
    if (saved?.handover) clearSent(saved);
  };
  // The number of the shell lookup whose answer may still be used.
  const lookup = useRef(0);
  // A lookup waits here for the daemon.
  const [asking, setAsking] = useState(initial.ask ? 1 : 0);
  const set = (next: StartDraft, store: boolean) => {
    latest.current = next;
    setDraft(next);
    stored.current = store;
    if (store && saveStart(next, base.current)) base.current = next;
  };
  /**
   * What the start itself notes about the draft: no change of the user's. What is said of a request
   * number (`of`) is dropped once the draft has another.
   */
  const record = (patch: Partial<StartDraft>, of?: string) => {
    if (of !== undefined && of !== latest.current.requestId) return;
    const before = latest.current;
    const next = { ...before, ...patch };
    if (!ownsDraft(false)) {
      // The open form still owns its writing. A reply never owns a newer draft.
      latest.current = next;
      setDraft(next);
    } else set(next, true);
  };
  /** A change of the form: what was sent is no longer what it holds, and a used number is left. */
  const update = (patch: Partial<StartDraft>) => {
    revision.current++;
    if (patch.kind !== undefined || patch.path !== undefined) {
      lookup.current++;
      setAsking(0);
      setProblem("");
    }
    set(
      {
        ...latest.current,
        sent: undefined,
        sentSettings: undefined,
        ...(latest.current.reused ? { requestId: crypto.randomUUID(), reused: false } : {}),
        ...patch,
      },
      // A handover edit stays here until the daemon checks it for secrets.
      !latest.current.handover && ownsDraft(),
    );
  };
  const resolve = (choice: "cancel" | "keep" | "replace") => {
    const saved = readStart();
    setConflict(undefined);
    if (choice === "cancel") return;
    if (choice === "keep") {
      if (saved) {
        lookup.current++;
        setAsking(0);
        setProblem("");
        acceptStoredStart();
        base.current = saved;
        set(saved, false);
        stored.current = true;
      }
      return;
    }
    if (saved && !sameStart(saved, conflict)) {
      setConflict(saved);
      return;
    }
    base.current = saved;
    if (!latest.current.handover) set(latest.current, true);
  };
  useLayoutEffect(
    () =>
      onStartDetached((before, after) => {
        if (sameStart(base.current, before)) base.current = after;
      }),
    [],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: The new draft belongs to the user even if its source was deleted elsewhere.
  useLayoutEffect(() => {
    if (!id || !gone || startOrigin(latest.current) !== id) return;
    forgetStart(new Set([id]));
    lookup.current++;
    setAsking(0);
    const saved = readStart();
    setConflict(sameStart(saved, base.current) ? undefined : saved);
    set(detached(latest.current), false);
    setProblem("앞의 작업을 찾을 수 없습니다. 폴더를 다시 선택하세요.");
  }, [id, gone]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: [바꾸기] is the user's own change, stored once.
  useEffect(() => {
    if (replacing && !latest.current.handover && ownsDraft()) set(latest.current, true);
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: asked once per request, for the pane that opened the form.
  useEffect(() => {
    if (!asking || state !== "ready") return;
    const mine = lookup.current;
    void defaultPlace(client, opening.source, scopeOf(useCurrentProject.getState())).then(({ kind, path, problem }) => {
      if (mine !== lookup.current) return;
      lookup.current++;
      setAsking(0);
      set({ ...latest.current, kind, path }, stored.current && ownsDraft());
      setProblem(problem ?? "");
    });
  }, [asking, state === "ready"]);
  useEffect(
    () => () => {
      lookup.current++;
    },
    [],
  );
  /** Back to where a form without a draft would start. */
  const reset = () => {
    if (!ownsDraft()) return;
    if (saveStart(undefined, base.current)) base.current = undefined;
    const next = firstDraft({ source: opening.source });
    set(next.draft, false);
    lookup.current++;
    setProblem(next.ask ? ASKING : "");
    setAsking((count) => (next.ask ? count + 1 : 0));
  };
  return { draft, problem, update, record, reset, source, ownsDraft, conflict, resolve, clearSent, cancelHandover };
}
