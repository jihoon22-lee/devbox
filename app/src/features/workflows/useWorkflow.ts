import type { QueryKey } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { WorkflowDefinition, WorkflowRun } from "../../rpc/gen/rpc";
import { mutationOptions, newAttempt, resultUncertain } from "../../rpc/mutationAttempt";
import { useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { isInvalidationPending } from "../../rpc/revisions";
import { beginEditorOperation } from "../../shell/editorQuit";
import { mainWindow } from "../../shell/mainWindow";
import { composing } from "../../workbench/input";
import { isDirect } from "./automation";
import { checkDraft, fork, newDraft, type Template } from "./graph";
import { bound, completeRun, problem, sameDefinition } from "./model";
import type { ReviewRequest } from "./Review";
import type { Control } from "./RunControl";
import { grantQuery } from "./useAutomationData";

type Page =
  | { kind: "list" | "invalid" }
  | { kind: "load"; id: string; version?: number }
  | { kind: "edit"; draft: WorkflowDefinition; base: WorkflowDefinition; copied?: string }
  | { kind: "progress"; id: string; min: number; lost?: boolean };

type Prompt = { draft: WorkflowDefinition; welcome: number; generation: number; request: ReviewRequest };

function initial(value?: string): Page {
  if (!value) return { kind: "list" };
  const parts = /^([a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12})(?:#([1-9][0-9]{0,9}))?$/u.exec(value);
  if (!parts || Number(parts[2]) > 0xffffffff) return { kind: "invalid" };
  return { kind: "load", id: parts[1]!, version: parts[2] ? Number(parts[2]) : undefined };
}

function editing(draft: WorkflowDefinition, copied?: string): Page {
  return { kind: "edit", draft, base: draft, copied };
}

const reads = { refetchOnMount: "always", refetchOnWindowFocus: "always" } as const;
const statements = [
  "workflows.list",
  "workflows.run",
  "workflows.definition",
  "workflows.revision",
  "workflows.grants",
  "workflows.automation_status",
];

export function useWorkflow(definition?: string) {
  const { client, generation, qc, state } = useRpcSession();
  const [before, page] = useState<string | null>(null);
  const [screen, set] = useState(() => initial(definition));
  const [request, ask] = useState<Prompt>();
  const [notice, say] = useState("");
  const [busy, setBusy] = useState(false);
  const writing = useRef(false);
  const online = state === "ready";
  const welcome = client.welcomeCount;
  const version = screen.kind === "load" ? screen.version : undefined;
  const id = screen.kind === "edit" && screen.draft.version ? screen.draft.id : screen.kind === "load" ? screen.id : "";
  const runId = screen.kind === "progress" ? screen.id : "";
  const listParams = { task: null, before };
  // Returning from a history cursor changes the key without remounting.
  // Refresh before re-enabling approval on a cached page.
  const list = useRpcQuery("workflows.list", listParams, { ...reads, staleTime: 0 });
  const current = useRpcQuery("workflows.definition", { id }, { ...reads, enabled: !!id && !version });
  const old = useRpcQuery("workflows.revision", { id, version: version ?? 0 }, { ...reads, enabled: !!version });
  const status = useRpcQuery("workflows.run", { id: runId }, { ...reads, enabled: !!runId });
  const grantParams = grantQuery(runId || null);
  const grants = useRpcQuery("workflows.grants", grantParams, { ...reads, enabled: !!runId });
  const grant = grants.data?.items.find((g) => g.runId === runId);
  useTopicInvalidation("workflows.changed", [
    ["workflows.list"],
    ["workflows.definition"],
    ["workflows.run"],
    ["workflows.grants"],
    ["workflows.automation_status"],
  ]);

  const source = version ? old : current;
  const loaded = source.data;
  const mismatched = loaded && (loaded.id !== id || (version && version !== loaded.version));
  useEffect(() => {
    if (screen.kind !== "load" || !loaded || !online || source.isError || source.isFetching || mismatched) return;
    const next = version ? editing(fork(loaded), loaded.id + "#" + version) : editing(loaded);
    set((page) => (page === screen ? next : page));
  }, [screen, source.isError, source.isFetching, online, loaded, mismatched, version]);

  const input = screen.kind === "edit" ? screen : undefined;
  const modified = !!input && (!input.draft.version || !sameDefinition(input.draft, input.base));
  const head = list.data?.definitions.find((d) => d.id === input?.draft.id);
  const stale =
    !!input &&
    ((input.base.version === 0 && !!head) ||
      (input.base.version > 0 &&
        ((!!head && head.version > input.base.version) ||
          (current.data && !current.isFetching && !sameDefinition(input.base, current.data)))));
  const run = status.data?.id === runId && completeRun(status.data) ? status.data : undefined;
  const header = list.data?.runs.find((r) => r.id === runId);
  const runStale =
    screen.kind === "progress" && !!status.data && (!run || run.change < Math.max(screen.min, header?.change ?? 0));
  const listReady = online && !list.isFetching && !list.isError && !!list.data;
  const canEdit =
    listReady && !busy && !!input && !stale && (!id || (!!current.data && !current.isError && !current.isFetching));
  const canControl =
    listReady &&
    !busy &&
    !!run &&
    !runStale &&
    !status.isError &&
    !status.isFetching &&
    !!grants.data &&
    !grants.isError &&
    !grants.isFetching;
  const valid = () => mainWindow() && !composing() && client.state === "ready" && welcome === client.welcomeCount;
  const fresh = (key: QueryKey, expected: unknown) => {
    const s = qc.getQueryState(key);
    return (
      !!s &&
      s.status === "success" &&
      s.fetchStatus === "idle" &&
      s.data === expected &&
      !s.isInvalidated &&
      !isInvalidationPending(qc, key)
    );
  };
  const freshList = () => fresh(["workflows.list", listParams], list.data);
  const freshEdit = () => canEdit && freshList() && (!id || fresh(["workflows.definition", { id }], current.data));
  const prompt =
    input &&
    !stale &&
    online &&
    request &&
    request.welcome === welcome &&
    request.generation === generation &&
    request.draft === input.draft
      ? request.request
      : undefined;
  const refresh = () => {
    for (const name of statements) void qc.invalidateQueries({ queryKey: [name] });
  };
  const navigate = (target: Page) => {
    if (writing.current || composing()) return;
    set(target);
    ask(undefined);
    say("");
  };
  const copy = (d: WorkflowDefinition) => navigate(editing(fork(d), d.id + (d.version ? "#" + d.version : "")));

  // The synchronous flag covers a second click before React has disabled controls.
  // No operation is queued: a lost write is reconciled using reads only.
  async function act<T>(job: () => Promise<T>, accept: (data: T) => void, lost?: () => void) {
    if (!valid() || writing.current) return;
    const release = beginEditorOperation();
    if (!release) return;
    writing.current = true;
    setBusy(true);
    say("");
    ask(undefined);
    try {
      const result = await job();
      if (welcome !== client.welcomeCount || client.state !== "ready") throw new RpcError("connection_lost");
      accept(result);
    } catch (error) {
      say(problem(error));
      if (
        resultUncertain(error) ||
        (error instanceof RpcError && ["workflows.unconfirmed", "internal"].includes(error.code))
      )
        lost?.();
      refresh();
    } finally {
      release();
      writing.current = false;
      setBusy(false);
    }
  }

  function review(kind: "save" | "preview") {
    if (!valid() || !input || !freshEdit() || checkDraft(input.draft)) return;
    const draft = input.draft;
    const stamp = { draft, generation, welcome };
    if (kind === "save" && modified) ask({ ...stamp, request: { kind: "save" } });
    if (kind !== "preview" || modified || !draft.version) return;
    void act(
      () => client.call("workflows.preview", { id: draft.id }),
      (preview) => {
        if (
          !preview.expect ||
          !sameDefinition(draft, preview.definition) ||
          !bound(draft, preview.bindings) ||
          !freshEdit()
        )
          throw new RpcError("workflows.changed");
        ask({ ...stamp, request: { kind: "preview", preview } });
      },
    );
  }

  function showRun(result: WorkflowRun, id: string, expected?: WorkflowDefinition) {
    if (result.id !== id || !completeRun(result) || (expected && !sameDefinition(expected, result.definition)))
      throw new RpcError("result_unknown");
    const key = ["workflows.run", { id }];
    qc.setQueryData<WorkflowRun>(key, (old) => (old && old.change > result.change ? old : result));
    set({ kind: "progress", id, min: result.change });
    refresh();
  }

  function accept() {
    if (!input || !prompt || !freshEdit()) return;
    const { draft } = input;
    if (prompt.kind === "save" && modified) {
      void act(
        () => client.call("workflows.save", draft, mutationOptions(client, newAttempt(client), false)),
        (saved) => {
          if (!sameDefinition({ ...draft, version: draft.version + 1 }, saved)) throw new RpcError("result_unknown");
          qc.setQueryData(["workflows.definition", { id: saved.id }], saved);
          set(editing(saved));
          refresh();
        },
      );
    } else if (prompt.kind === "preview" && !modified && draft.version > 0) {
      const requestId = crypto.randomUUID();
      const params = { id: draft.id, requestId, expect: prompt.preview.expect };
      void act(
        () => client.call("workflows.start", params, mutationOptions(client, newAttempt(client, requestId), false)),
        (result) => showRun(result, requestId, draft),
        () => set({ kind: "progress", id: requestId, min: 1, lost: true }),
      );
    }
  }

  function control(choice: Control) {
    if (
      !run ||
      !canControl ||
      isDirect(run, grant) ||
      !freshList() ||
      !fresh(["workflows.grants", grantParams], grants.data) ||
      !fresh(["workflows.run", { id: run.id }], run)
    )
      return;
    const params = { id: run.id, expect: run.change };
    void act(
      () => {
        const opts = mutationOptions(client, newAttempt(client), false);
        if (choice.kind === "confirm")
          return client.call("workflows.confirm", { ...params, step: choice.step, approve: choice.approve }, opts);
        const method = { pause: "workflows.pause", resume: "workflows.resume", cancel: "workflows.cancel" } as const;
        return client.call(method[choice.kind], params, opts);
      },
      (result) => {
        if (result.change <= run.change) throw new RpcError("result_unknown");
        showRun(result, run.id, run.definition);
      },
    );
  }

  return {
    screen,
    list,
    before,
    page,
    online,
    busy,
    notice,
    run,
    grant,
    runStale,
    input,
    modified,
    prompt,
    welcome,
    generation,
    stale: !!stale,
    canEdit,
    canControl,
    listReady,
    mismatched,
    review,
    accept,
    control,
    copy,
    sourceError: version ? old.error : id ? current.error : undefined,
    runError: runId ? status.error || grants.error : undefined,
    refresh: () => {
      ask(undefined);
      say("");
      refresh();
      for (const name of ["projects.list", "agents.profiles", "agents.list", "runtime.runs", "runtime.list"])
        if (input) void qc.invalidateQueries({ queryKey: [name] });
    },
    editing: (draft: WorkflowDefinition) => {
      if (input && !writing.current) set({ ...input, draft });
    },
    pending: () => writing.current,
    create: (template?: Template) => navigate(editing(newDraft(template))),
    open: (id: string) => navigate({ kind: "load", id }),
    progress: (id: string, min: number) => navigate({ kind: "progress", id, min }),
    back: () => navigate({ kind: "list" }),
    dismiss: () => ask(undefined),
  };
}
