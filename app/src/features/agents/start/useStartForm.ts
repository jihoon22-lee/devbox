import { useEffect, useRef, useState } from "react";
import { useRpcSession } from "../../../rpc/RpcProvider";
import type { StartSource } from "../../../shell/startSource";
import { scopeOf, useCurrentProject } from "../../projects/store";
import type { AgentDraft } from "../ui";
import { type StartDraft, sameWriting, useStartDraft } from "./startDraft";
import { defaultPlace, placeWithoutShell, unknownFolder } from "./startPlace";

export interface Opening {
  stored?: StartDraft;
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
  // The number of the shell lookup whose answer may still be used.
  const lookup = useRef(0);
  // A lookup waits here for the daemon.
  const [asking, setAsking] = useState(initial.ask ? 1 : 0);
  const set = (next: StartDraft, store: boolean) => {
    latest.current = next;
    setDraft(next);
    stored.current = store;
    if (store) useStartDraft.getState().save(next);
  };
  /**
   * What the start itself notes about the draft: no change of the user's. What is said of a request
   * number (`of`) is dropped once the draft has another.
   */
  const record = (patch: Partial<StartDraft>, of?: string) => {
    if (of !== undefined && of !== latest.current.requestId) return;
    const before = latest.current;
    const next = { ...before, ...patch };
    if (before.past && stored.current && !sameWriting(before)) {
      // The open form still owns its writing. A reply never owns a newer draft.
      latest.current = next;
      setDraft(next);
    } else set(next, true);
  };
  /** A change of the form: what was sent is no longer what it holds, and a used number is left. */
  const update = (patch: Partial<StartDraft>) => {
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
      true,
    );
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: [바꾸기] is the user's own change, stored once.
  useEffect(() => {
    if (!replacing) return;
    stored.current = true;
    useStartDraft.getState().save(latest.current);
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: asked once per request, for the pane that opened the form.
  useEffect(() => {
    if (!asking || state !== "ready") return;
    const mine = lookup.current;
    void defaultPlace(client, opening.source, scopeOf(useCurrentProject.getState())).then(({ kind, path, problem }) => {
      if (mine !== lookup.current) return;
      lookup.current++;
      setAsking(0);
      set({ ...latest.current, kind, path }, stored.current);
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
    if (!latest.current.past || sameWriting(latest.current)) useStartDraft.getState().clear();
    const next = firstDraft({ source: opening.source });
    set(next.draft, false);
    lookup.current++;
    setProblem(next.ask ? ASKING : "");
    setAsking((count) => (next.ask ? count + 1 : 0));
  };
  return { draft, problem, update, record, reset };
}
