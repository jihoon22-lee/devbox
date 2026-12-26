import { type KeyboardEvent, useCallback, useRef, useState } from "react";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type { Choice, DatabaseChange, DatabaseDefinition, FieldType, Op, View } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { watchKeys } from "../../documents/composition";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { readAgain, settleNote } from "../rewrite";
import { differences, overlaps } from "./definitionMerge";
import { checkOnce, once } from "./once";
import { closingDatabase, unsaved, unsure, useDialogDraft } from "./rowChanges";

export type Applied = { ok: true; definition: DatabaseDefinition } | { ok: false; text: string; changed: boolean };
type At = { path: string; id: string; rev: string };
type Wanted = (definition: DatabaseDefinition) => boolean;
const changedText =
  "다른 곳에서 정의가 바뀌었습니다. 적은 것은 그대로 두었습니다. [적용]을 다시 누르면 지금 정의에 적용합니다.";

async function read(client: RpcClient, at: At) {
  const answer = await client.call("notes.database_view", {
    at: { by: "path", path: at.path },
    view: null,
    cursor: null,
  });
  if (answer.path !== at.path || answer.id !== at.id || answer.problem || answer.definition?.id !== at.id)
    throw new RpcError("internal");
  return answer.definition;
}

async function connected<T>(client: RpcClient, work: (signal: AbortSignal) => Promise<T>) {
  const controller = new AbortController();
  const off = client.onState((state) => {
    if (state !== "ready") controller.abort();
  });
  try {
    return await work(controller.signal);
  } finally {
    off();
  }
}

export function freshPress(event: KeyboardEvent<HTMLButtonElement>) {
  if (
    (event.key === "Enter" || event.key === " ") &&
    (event.repeat || event.nativeEvent.isComposing || event.keyCode === 229)
  )
    event.preventDefault();
}

async function attempt(
  client: RpcClient,
  at: At,
  change: DatabaseChange,
  wanted: Wanted,
  checkOnly: boolean,
): Promise<Applied> {
  const check = async () => {
    const d = await read(client, at);
    return wanted(d) ? d : null;
  };
  const send = async (signal: AbortSignal) => {
    await settleNote(at.path);
    if (signal.aborted) throw new RpcError("connection_lost");
    return (await client.call("notes.database_update", { ...at, change })).definition;
  };
  // Stop waiting for reconnect, keeping an uncertain result for read-only verification.
  const answer = await connected(client, (signal) =>
    checkOnly ? checkOnce(client, check, signal) : once(client, () => send(signal), check, signal),
  );
  if ("done" in answer) {
    readAgain(at.path);
    return { ok: true, definition: answer.done };
  }
  if ("refused" in answer) {
    const { code, detail } = answer.refused;
    if (code === "notes.state_changed" && (detail as { what?: string } | undefined)?.what === "definition")
      return { ok: false, changed: true, text: changedText };
    const reason = messageFor(code, detail);
    return {
      ok: false,
      changed: false,
      text: code === "notes.open_unsaved" ? unsaved : visible([reason.title, reason.action].filter(Boolean).join(" ")),
    };
  }
  return { ok: false, changed: false, text: "unsure" in answer ? unsure : "적용하지 못했습니다." };
}

export function applyDefinition(client: RpcClient, at: At, change: DatabaseChange, wanted: Wanted): Promise<Applied> {
  return attempt(client, at, change, wanted, false);
}

const op = (op: Op, name: string) => ({ op, name });
const presence = [op("empty", "비어 있음"), op("filled", "값 있음")];
const is = op("is", "같음");
const text = [is, op("contains", "포함"), ...presence];
const range = (before: string, after: string) => [
  is,
  op("before", before),
  op("after", after),
  op("between", "범위"),
  ...presence,
];
export const opsFor: Record<FieldType | "title", readonly { op: Op; name: string }[]> = {
  title: text,
  text,
  url: text,
  number: range("작음", "큼"),
  date: range("이전", "이후"),
  checkbox: [op("is", "체크됨"), op("is", "체크 안 됨"), ...presence],
  select: [is, ...presence],
  status: [is, ...presence],
  multi: [op("any", "하나라도 포함"), op("all", "모두 포함"), ...presence],
};

function sameOptions(left?: Choice[], right?: Choice[]) {
  return (
    left?.length === right?.length &&
    (!left || left.every((item, i) => item.value === right?.[i]?.value && item.name === right[i]?.name))
  );
}
function sameView(a: View, b: View) {
  return (
    a.id === b.id &&
    a.name === b.name &&
    a.type === b.type &&
    a.groupBy === b.groupBy &&
    JSON.stringify(a.columns) === JSON.stringify(b.columns) &&
    a.filters.length === b.filters.length &&
    a.filters.every(
      ({ key, op, value }, i) =>
        key === b.filters[i]?.key &&
        op === b.filters[i]?.op &&
        JSON.stringify(value) === JSON.stringify(b.filters[i]?.value),
    ) &&
    a.sort.length === b.sort.length &&
    a.sort.every(({ key, dir }, i) => key === b.sort[i]?.key && dir === b.sort[i]?.dir)
  );
}
function matches(change: DatabaseChange): Wanted {
  return ({ fields, views }) => {
    switch (change.kind) {
      case "add_view":
      case "set_view":
        return views.some((v) => sameView(v, change.view));
      case "remove_view":
        return !views.some((v) => v.id === change.id);
      case "add_field": {
        const { key, name, type, options } = change.field;
        return (
          fields.some((f) => f.key === key && f.name === name && f.type === type && sameOptions(f.options, options)) &&
          (change.view === null || views.some((v) => v.id === change.view && v.columns.includes(key)))
        );
      }
      case "remove_field":
        return !fields.some((f) => f.key === change.key);
      case "rename_field":
        return fields.some((f) => f.key === change.key && f.name === change.name);
      case "set_options":
        return fields.some((f) => f.key === change.key && sameOptions(f.options, change.options));
    }
  };
}

export interface Settings {
  path: string;
  definition: DatabaseDefinition;
  onClose(saved?: DatabaseChange): void;
}

// The opening revision belongs to this dialog. Only an explicit refusal can advance it.
export function useDefinitionChange(props: Settings) {
  const { client, state } = useRpcSession();
  const [overlap, noteOverlap] = useState<string[]>([]);
  const [changes, describe] = useState<string[]>([]);
  const [definition, replace] = useState(props.definition);
  const [refusals, count] = useState(0);
  const [text, explain] = useState("");
  const [busy, wait] = useState(false);
  const [verify, keep] = useState<DatabaseChange>();
  const [refresh, needRead] = useState(false);
  const sending = useRef(false);
  const keys = useRef<ReturnType<typeof watchKeys>>(undefined);
  function held() {
    return keys.current?.composing() || keys.current?.held();
  }
  const frozen = useDialogDraft(busy || !!text || !!verify || refresh);
  const offline = frozen || state !== "ready";
  async function submit(draft?: DatabaseChange) {
    if (closingDatabase() || sending.current || client.state !== "ready" || held()) return;
    sending.current = true;
    wait(true);
    const change = verify ?? draft;
    const at = { path: props.path, id: definition.id, rev: definition.rev };
    try {
      if (!refresh) {
        if (!change) return;
        const wanted = matches(change);
        const result = verify
          ? await attempt(client, at, change, wanted, true)
          : await applyDefinition(client, at, change, wanted);
        if (result.ok) {
          props.onClose(change);
          return;
        }
        count((value) => value + 1);
        keep(result.text === unsure ? change : undefined);
        if (!result.changed) {
          explain(result.text);
          return;
        }
      }
      const latest = await connected(client, (signal) => checkOnce(client, () => read(client, at), signal));
      needRead(!("done" in latest));
      if ("done" in latest) {
        const changes = differences(definition, latest.done, (row) => {
          const kind = latest.done.fields.find((f) => f.key === row.key)?.type ?? "title";
          if (kind === "checkbox" && row.op === "is") return opsFor.checkbox[row.value === "false" ? 1 : 0]!.name;
          return opsFor[kind].find((o) => o.op === row.op)?.name ?? "조건";
        });
        if (change) noteOverlap(overlaps(definition, latest.done, change));
        describe(changes.length ? changes : ["정의에서 이 창에 표시하지 않는 내용이 바뀌었습니다."]);
        replace(latest.done);
      }
      explain("done" in latest ? changedText : "최신 내용을 읽지 못했습니다.");
    } finally {
      sending.current = false;
      wait(false);
    }
  }
  function close() {
    if (!sending.current && !held()) props.onClose();
  }
  const watch = useCallback((node: HTMLDivElement | null) => {
    if (!node) return;
    const tracker = watchKeys(node);
    keys.current = tracker;
    return () => {
      tracker.stop();
      keys.current = undefined;
    };
  }, []);
  return {
    definition,
    refusals,
    changes,
    overlap,
    busy,
    offline,
    text,
    submit,
    close,
    watch,
    locked: frozen || busy || !!verify,
    retry: verify ? "다시 확인" : refresh ? "다시 읽기" : undefined,
  };
}

export function validName(name: string) {
  return !!name.trim() && Array.from(name).length <= 200 && !/\p{Cc}/u.test(name);
}
