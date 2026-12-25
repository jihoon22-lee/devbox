import { useLayoutEffect } from "react";
import { create } from "zustand";
import { type RpcClient, RpcError } from "../../../rpc/client";
import type {
  CellValue,
  DiskRev,
  Field,
  Filter,
  Row,
  RowOfNote,
  RowUpdated,
  ShownDatabase,
} from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import { useToasts } from "../../../ui";
import { sameRev } from "../../documents/machine";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { noteKey } from "../notePaths";
import { readAgain, settleNote } from "../rewrite";
import { sameValue } from "./cellInput";
import { checkOnce, once } from "./once";

export interface PendingChange {
  database: ShownDatabase;
  view?: string;
  path: string;
  row: string | null;
  title: string;
  field: Field;
  was: CellValue | null;
  value: CellValue | null;
  state: "sending" | "checking" | "refused" | "unsure" | "invalid";
  typed?: string;
  newId?: boolean;
  text?: string;
  current?: CellValue | null;
  evidence?: RowEvidence;
  needsRead?: boolean;
}
type Change = Omit<PendingChange, "state">;
type Reread = (updated: RowUpdated) => Promise<unknown>;
interface Confirmed {
  value: CellValue | null;
  at: number;
}
interface State {
  changes: Record<string, PendingChange>;
  confirmed: Record<string, Confirmed>;
  frozen: boolean;
  blocked?: { key: string; item: PendingChange; disconnected: boolean };
}
export const useRowChanges = create<State>(() => ({ changes: {}, confirmed: {}, frozen: false }));
let sequence = 0;
export const readStamp = () => ++sequence;
export const cellKey = (database: string, id: string | null, path: string, key: string) =>
  JSON.stringify([database, id, id === null ? path : null, key]);
function confirm(change: Change, value: CellValue | null) {
  const key = cellKey(change.database.id, change.row, change.path, change.field.key);
  useRowChanges.setState(({ confirmed }) => ({ confirmed: { ...confirmed, [key]: { value, at: readStamp() } } }));
}
export function forgetConfirmed(key: string, at: number) {
  const confirmed = { ...useRowChanges.getState().confirmed };
  if (!confirmed[key] || confirmed[key].at >= at) return;
  delete confirmed[key];
  useRowChanges.setState({ confirmed });
}
export const changeKey = (path: string, key: string) => JSON.stringify([path, key]);
export function belongsTo(item: PendingChange, row: Pick<Row, "id" | "path">) {
  return item.row === row.id && ((!!row.id && !item.newId) || item.path === row.path);
}
export function changeFor(
  all: Record<string, PendingChange>,
  database: string,
  row: Pick<Row, "id" | "path">,
  key: string,
) {
  return Object.values(all).find(
    (item) => item.database.id === database && item.field.key === key && belongsTo(item, row),
  );
}
const changes = () => useRowChanges.getState().changes;
const queues = new Map<string, Promise<void>>();
const controls = new Set<() => void>();
export function registerCell(finish: () => void) {
  controls.add(finish);
  return () => {
    controls.delete(finish);
  };
}

// Both native close paths use cellsReady before acknowledging a close round.
const drafts = new Set<symbol>();
export function useDialogDraft(dirty: boolean) {
  useLayoutEffect(() => {
    if (!dirty) return;
    const id = Symbol();
    drafts.add(id);
    return () => {
      drafts.delete(id);
    };
  }, [dirty]);
  return useRowChanges((s) => s.frozen);
}
export const closingDatabase = () => useRowChanges.getState().frozen;
const owners = new Set<symbol>();
const jobs = new Map<AbortController, RpcClient>();
export function releaseCells(owner: symbol) {
  if (owners.delete(owner) && !owners.size) useRowChanges.setState({ frozen: false });
}
export function cellsReady() {
  return !drafts.size && !controls.size && !queues.size && !Object.keys(changes()).length;
}

/** Flush synchronously before taking the lock. Document preparation may take a user decision. */
export function finishCells(owner: symbol): Promise<boolean> | undefined {
  for (const finish of [...controls]) {
    controls.delete(finish);
    finish();
  }
  owners.add(owner);
  useRowChanges.setState({ frozen: true });
  if (!cellsReady()) return drainCells();
}
async function drainCells() {
  let disconnected = false;
  const subscriptions = Array.from(jobs, ([controller, client]) => {
    const stop = () => {
      disconnected = true;
      controller.abort();
    };
    if (client.state !== "ready") stop();
    return client.onState((state) => {
      if (state !== "ready") stop();
    });
  });
  try {
    await Promise.all([...queues.values()]);
  } finally {
    for (const off of subscriptions) off();
  }
  const kept = Object.entries(changes())[0];
  if (kept) {
    const [key, item] = kept;
    useRowChanges.setState({ blocked: { key, item, disconnected } });
  }
  if (disconnected) useToasts.getState().push({ tone: "warn", title: "연결이 끊겨 닫지 않았습니다." });
  return !disconnected && cellsReady();
}
export const unsaved = "이 노트를 편집하는 창이 답하지 않았습니다. 그 창에서 저장한 뒤 다시 시도해 주세요.";
const removed = "속성이나 선택지가 그사이 바뀌어 저장하지 않았습니다.";

export function valueName(field: Field, value: CellValue | null): string {
  if (value === null) return "미지정";
  const name = (item: string) => field.options?.find((option) => option.value === item)?.name ?? item;
  return visible(Array.isArray(value) ? value.map(name).join(", ") : name(value));
}

function put(key: string, change: PendingChange) {
  useRowChanges.setState({ changes: { ...changes(), [key]: change } });
}
function clear(key: string) {
  const next = { ...changes() };
  delete next[key];
  useRowChanges.setState({ changes: next });
}
export function dropChange(key: string): void {
  const item = changes()[key];
  if (item && (item.state === "refused" || item.state === "unsure" || item.state === "invalid")) clear(key);
}

function unusedKey(path: string, field: string) {
  let key = changeKey(path, field);
  while (changes()[key]) key += ".";
  return key;
}

export function keepInvalid(change: Omit<PendingChange, "state" | "value">, typed: string): void {
  put(unusedKey(change.path, change.field.key), { ...change, value: null, typed, state: "invalid" });
}

export function canRetry(change: PendingChange, fields: Field[]): boolean {
  if (change.newId) return true;
  const field = fields.find((f) => f.key === change.field.key);
  if (change.text === removed || !field || field.type !== change.field.type) return false;
  const { value } = change;
  return (
    value === null ||
    !field.options ||
    (Array.isArray(value) ? value : [value]).every(
      (item) =>
        field.options?.some((o) => o.value === item) ||
        (field.type === "multi" && Array.isArray(change.was) && change.was.includes(item)),
    )
  );
}

function matches(change: Change, row: Row): boolean {
  const cell = Object.hasOwn(row.cells, change.field.key) ? row.cells[change.field.key] : undefined;
  if (cell?.issue?.kind === "unread" || cell?.issue?.kind === "long") return false;
  const actual = cell?.value ?? null;
  return sameValue(actual, change.value);
}

function sameRow(
  change: Change,
  answer: RowOfNote,
): answer is RowOfNote & {
  row: Row;
  page: NonNullable<RowOfNote["page"]>;
  definition: NonNullable<RowOfNote["definition"]>;
} {
  const { row, database, page, definition, problem } = answer;
  return (
    !!row &&
    ((!!change.row && !change.newId) || row.path === change.path) &&
    row.id === change.row &&
    (change.newId ? row.problem?.kind === "same_id" : !row.problem) &&
    database === change.database.id &&
    !!page &&
    !problem &&
    definition?.id === database
  );
}

const moved = messageFor("notes.state_changed", { what: "row" }).title;
export const unsure = "저장됐는지 확인하지 못했습니다.";
const lookup = (client: RpcClient, change: Change) =>
  client.call("notes.row", {
    at:
      change.row && !change.newId
        ? { by: "id", database: change.database.id, id: change.row }
        : { by: "path", path: change.path },
  });

/** A cached view is only a hint. Only the current file can settle a late save. */
export async function reconcileRow(
  client: RpcClient,
  key: string,
  item: PendingChange,
  groups: { rows: Row[] }[],
  shown: string[],
) {
  if (item.newId) return;
  if (item.text !== unsaved || !item.row || !shown.includes(item.field.key)) return;
  if (!groups.some((g) => g.rows.some((r) => r.id === item.row && !r.problem && matches(item, r)))) return;
  try {
    const answer = await lookup(client, item);
    if (changes()[key] !== item || !sameRow(item, answer) || !canRetry(item, answer.definition.fields)) return;
    if (matches(item, answer.row)) dropChange(key);
  } catch {
    // A failed background read cannot resolve a refusal.
  }
}

function filterText(field: Field, left: Filter) {
  const name = left.key === field.key ? visible(field.name) : left.key === "title" ? "제목" : visible(left.key);
  const suffix: Record<Filter["op"], string> = {
    is: "",
    before: " 이전",
    after: " 이후",
    between: " 사이",
    contains: " 포함",
    any: " 중 하나 포함",
    all: " 모두 포함",
    empty: "값 없음",
    filled: "값 있음",
  };
  const label =
    left.value === undefined
      ? ""
      : valueName(left.key === field.key ? field : { ...field, options: undefined }, left.value);
  return name + ": " + label + suffix[left.op];
}

// notes.row.rev belongs to the whole index. Keep only the file revision, never its text.
async function revision(client: RpcClient, path: string): Promise<DiskRev | undefined> {
  const key = noteKey(path);
  try {
    const disk = await client.call("documents.read", { key });
    if (disk.key.root === key.root && disk.key.path === path && disk.text !== null) return disk.rev ?? undefined;
  } catch {
    // An unavailable baseline cannot authorize a retry.
  }
}
export interface RowEvidence {
  database: string;
  path: string;
  revision: Promise<DiskRev | undefined>;
  assigned?: string;
}
const openRows = new Set<RowEvidence>();
export function beginRow(client: RpcClient, database: string, path: string): RowEvidence {
  return { database, path, revision: revision(client, path) };
}
export function watchRow(evidence: RowEvidence) {
  openRows.add(evidence);
  return () => {
    openRows.delete(evidence);
  };
}

async function handOff(original: RowEvidence, id: string) {
  const before = await original.revision;
  if (!before) return;
  const drafts = new Set(openRows);
  for (const item of Object.values(changes())) {
    if (item.row === null && item.evidence && item.state !== "unsure") drafts.add(item.evidence);
  }
  for (const draft of drafts) {
    if (draft.path === original.path && draft.database === original.database && sameRev(before, await draft.revision))
      draft.assigned = id;
  }
  for (const [key, item] of Object.entries(changes())) {
    if (
      item.row === null &&
      item.path === original.path &&
      item.database.id === original.database &&
      item.evidence?.assigned === id &&
      drafts.has(item.evidence)
    )
      put(key, { ...item, row: id });
  }
}

function refuse(key: string, change: Change, error: unknown) {
  const e = error instanceof RpcError ? error : new RpcError("internal");
  const detail = e.detail as { what?: string; current?: CellValue | null } | undefined;
  if (e.code === "notes.state_changed" && detail?.what === "value" && detail.current !== undefined) {
    confirm(change, detail.current);
    put(key, { ...change, state: "refused", current: detail.current });
    return;
  }
  const reason = messageFor(e.code, e.detail);
  const text =
    e.code === "notes.open_unsaved" ? unsaved : visible([reason.title, reason.action].filter(Boolean).join(" "));
  put(key, { ...change, state: "refused", text });
}

async function saved(key: string, change: Change, answer: RowUpdated, reread: Reread) {
  const prior = cellKey(change.database.id, change.row, change.path, change.field.key);
  if (useRowChanges.getState().confirmed[prior]) forgetConfirmed(prior, readStamp());
  readAgain(change.path);
  const read = async () => {
    try {
      return (await reread(answer)) !== null;
    } catch {
      return false;
    }
  };
  const fresh = await read();
  if (change.row === null && answer.path === change.path && change.evidence) await handOff(change.evidence, answer.row);
  clear(key);
  const push = useToasts.getState().push;
  if (!fresh)
    push({
      tone: "warn",
      title: "저장했습니다. 목록을 다시 읽지 못했습니다.",
      action: { label: "다시 읽기", run: () => void read() },
    });
  if (answer.left) {
    const { field, value } = change;
    push({
      tone: "info",
      title: `‘${visible(change.title)}’을 ‘${valueName(field, value)}’로 옮겼습니다. 이 보기의 필터(${filterText(field, answer.left)})에 맞지 않아 보이지 않습니다.`,
    });
  }
}

async function run(
  client: RpcClient,
  key: string,
  reread: Reread,
  mode: "send" | "retry" | "check" | "read",
  signal: AbortSignal,
) {
  const item = changes()[key];
  if (!item) return;
  let { path } = item;
  const { field, value, was, title, view } = item;
  const change: Change = {
    path,
    field,
    value,
    was,
    title,
    view,
    database: item.database,
    row: item.row ?? item.evidence?.assigned ?? null,
    evidence: item.evidence,
    newId: item.newId,
  };
  let reason = unsure;
  const uncertain = () => put(key, { ...change, state: "unsure", text: reason });
  const unverified = () => put(key, { ...change, state: "unsure", needsRead: true, text: moved });
  const offline = () => put(key, { ...change, state: "refused", text: "데몬에 연결되면 바꿀 수 있습니다." });
  if (signal.aborted) return mode === "check" ? uncertain() : offline();
  if (change.row === null && (mode === "send" || mode === "retry")) await settleNote(path);
  // An unresolved first ID cannot be borrowed from the occupant of this path.
  if (
    mode === "send" &&
    item.row === null &&
    Object.values(changes()).some(
      (other) =>
        other !== item &&
        other.database.id === item.database.id &&
        other.path === item.path &&
        other.row === null &&
        other.state === "unsure",
    )
  )
    return uncertain();
  if (mode === "retry" || mode === "read") {
    try {
      const answer = await lookup(client, change);
      if (!sameRow(change, answer)) return unverified();
      path = answer.row.path;
      change.path = path;
      const { definition, page } = answer;
      if (!canRetry(item, definition.fields)) {
        put(key, { ...change, state: "refused", text: removed });
        return;
      }
      change.database = { ...change.database, path: page.path, fieldsRev: definition.fieldsRev };
      if (!item.newId) {
        change.field = definition.fields.find((f) => f.key === field.key)!;
        if (!matches({ ...change, value: was }, answer.row)) {
          const cell = answer.row.cells[field.key];
          if (change.row === null || cell?.issue) return unverified();
          return refuse(
            key,
            change,
            new RpcError("notes.state_changed", { what: "value", current: cell?.value ?? null }),
          );
        }
      }
    } catch {
      return unverified();
    }
  }
  // Check the original file after any row lookup, immediately before sending.
  if (change.row === null && mode !== "check") {
    const evidence = change.evidence;
    if (!evidence && mode !== "send") return unverified();
    if (evidence && (evidence.path !== path || evidence.database !== change.database.id)) return unverified();
    const before = await evidence?.revision;
    const current = beginRow(client, change.database.id, path);
    const latest = await current.revision;
    if (!latest || (evidence && !sameRev(before, latest))) return unverified();
    change.evidence ??= current;
  }
  if (mode === "read") return put(key, { ...change, state: "refused", text: "다시 읽었습니다." });
  if (mode === "retry" || (change.row === null && mode === "send")) put(key, { ...change, state: "sending" });
  const check = async (): Promise<RowUpdated | null> => {
    const answer = await lookup(client, change);
    if (!sameRow(change, answer)) {
      reason = moved;
      throw new RpcError("internal");
    }
    // new_id has no caller-chosen replacement. A read cannot prove which request assigned it.
    if (item.newId) throw new RpcError("internal");
    if (!canRetry(item, answer.definition.fields)) throw new RpcError("internal");
    change.path = answer.row.path;
    if (!answer.row.id) {
      const before = await change.evidence?.revision;
      if (before && matches({ ...change, value: was }, answer.row) && sameRev(before, await revision(client, path)))
        return null;
      throw new RpcError("internal");
    }
    if (!matches(change, answer.row)) return null;
    return { path: answer.row.path, row: answer.row.id, value, left: null };
  };
  const send = async () => {
    if (change.row !== null) await settleNote(path);
    if (signal.aborted) throw new RpcError("connection_lost");
    try {
      return await client.call("notes.row_update", {
        path,
        row: change.row,
        rev: change.row === null ? ((await change.evidence?.revision)?.hash ?? null) : null,
        database: change.database,
        view: view ?? null,
        change: item.newId ? { kind: "new_id" } : { kind: "set", key: field.key, was, value },
      });
    } catch (error) {
      if (error instanceof RpcError && (error.code === "connection_lost" || error.code === "internal"))
        put(key, { ...change, state: "checking" });
      throw error;
    }
  };
  const result = mode === "check" ? await checkOnce(client, check, signal) : await once(client, send, check, signal);
  if (
    "done" in result &&
    item.newId &&
    (result.done.path !== path || !result.done.row || result.done.row === change.row)
  )
    return uncertain();
  if ("done" in result) await saved(key, change, result.done, reread);
  else if ("refused" in result) refuse(key, change, result.refused);
  else if ("unsure" in result) uncertain();
  else put(key, { ...change, state: "refused", text: "바꾸지 못했습니다." });
}

async function enqueue(
  client: RpcClient,
  key: string,
  change: Change,
  reread: Reread,
  mode: "send" | "retry" | "check" | "read",
) {
  // Ordinary rows keep one queue even when their verified path changes.
  const queue = change.row && !change.newId ? JSON.stringify([change.database.id, change.row]) : change.path;
  put(key, { ...change, state: mode === "check" ? "checking" : "sending" });
  const previous = queues.get(queue) ?? Promise.resolve();
  const controller = new AbortController();
  jobs.set(controller, client);
  const task = previous.then(() => run(client, key, reread, mode, controller.signal));
  queues.set(queue, task);
  try {
    await task;
  } finally {
    jobs.delete(controller);
    if (queues.get(queue) === task) queues.delete(queue);
  }
}

export async function changeValue(client: RpcClient, change: Change, reread: Reread): Promise<void> {
  if (owners.size) return;
  if (change.evidence?.assigned) change = { ...change, row: change.evidence.assigned };
  if (
    (!change.newId && sameValue(change.was, change.value)) ||
    changeFor(changes(), change.database.id, { path: change.path, id: change.row }, change.field.key)
  )
    return;
  // Keep an older occupant's notice reachable even when its path has been reused.
  const key = unusedKey(change.path, change.field.key);
  if (change.row === null && !change.evidence && queues.has(change.path))
    change = { ...change, evidence: beginRow(client, change.database.id, change.path) };
  // A connection can drop after an editor opens. Keep that draft for an explicit retry.
  if (client.state !== "ready") {
    put(key, { ...change, state: "refused", text: "데몬에 연결되면 바꿀 수 있습니다." });
    return;
  }
  await enqueue(client, key, change, reread, "send");
}

/** Keep the same slot, including its original identity, until the repair has actually succeeded. */
export async function repairChange(client: RpcClient, key: string, value: CellValue | null, reread: Reread) {
  const item = changes()[key];
  if (owners.size || item?.state !== "invalid") return;
  if (sameValue(item.was, value)) return dropChange(key);
  const { typed, state, ...change } = item;
  if (client.state !== "ready") {
    put(key, { ...change, value, state: "refused", text: "데몬에 연결되면 바꿀 수 있습니다." });
    return;
  }
  await enqueue(client, key, { ...change, value }, reread, "retry");
}

export async function retryChange(client: RpcClient, key: string, reread: Reread): Promise<void> {
  const item = changes()[key];
  if (owners.size || !item || client.state !== "ready" || (item.state !== "refused" && item.state !== "unsure")) return;
  const { current, text, state, needsRead, ...change } = item;
  if (current !== undefined) change.was = current;
  await enqueue(client, key, change, reread, needsRead ? "read" : state === "unsure" ? "check" : "retry");
}
