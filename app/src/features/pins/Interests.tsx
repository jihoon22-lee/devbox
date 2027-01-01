import { ChevronDown, ChevronRight, Pin } from "lucide-react";
import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { RpcError } from "../../rpc/client";
import type { ChangePin, PinFactKind, PinRow, PinsPage, PinTarget } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { pacer } from "../../rpc/paced";
import { useRpcMutation, useRpcQuery, useTopicInvalidation } from "../../rpc/query";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Button, type MenuItem, useToasts } from "../../ui";
import { openTarget } from "../../workbench/open";
import { type Target, validId } from "../../workbench/target";
import { useCurrentProject } from "../projects/store";
import s from "./Interests.module.css";

type Preview = { time: number; count: number; changes: number };
const summary = (page: PinsPage): Preview => ({
  time: page.atMs,
  count: page.items.length,
  changes: page.items.reduce((n, p) => n + p.changes.length, 0),
});
// Retain only totals for the connecting screen. No names, routes, content or action tokens.
function restore(key: string): Preview | undefined {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null");
    if (
      value &&
      [value.time, value.count, value.changes].every((x) => Number.isSafeInteger(x) && x >= 0) &&
      value.count <= 32 &&
      value.changes <= 32 * 24 &&
      value.time <= 8640000000000000
    )
      return { time: value.time, count: value.count, changes: value.changes };
  } catch {
    /* No storage available. */
  }
}

function targetFor(item: Target): PinTarget | undefined {
  switch (item.kind) {
    case "source":
      return { kind: "project", id: item.projectId };
    case "agent":
      return { kind: "task", id: item.id };
    case "run":
      return { kind: "run", id: item.id };
    case "document":
      return item.root === "vault" ? { kind: "note", id: item.path } : undefined;
  }
}
function show(target: PinTarget) {
  if (!validId(target.id) && target.kind !== "note") return;
  switch (target.kind) {
    case "project":
      useCurrentProject.getState().set(target.id);
      return openTarget({ kind: "source", projectId: target.id });
    case "task":
      return openTarget({ kind: "agent", id: target.id });
    case "run":
      return openTarget({ kind: "run", id: target.id });
    case "note":
      return openTarget({ kind: "document", root: "vault", path: target.id });
  }
}
const same = (a: PinTarget, b: PinTarget) => a.kind === b.kind && a.id === b.id;
const keys = [["agents.pins", {}]];

const Context = createContext<ReturnType<typeof useInterests> | null>(null);

function useInterests() {
  const { client, state, qc } = useRpcSession();
  const cache = "devbox.interests.v1." + client.instance;
  const list = useRpcQuery("agents.pins", {}, { staleTime: Infinity });
  const update = useRpcMutation("agents.change_pin");
  const writing = useRef(false);
  const [previous, setPrevious] = useState(() => restore(cache));
  const present = state === "ready" && !!list.data && !list.error && !list.isFetching;
  useTopicInvalidation("agents.pins_changed", keys);
  useEffect(() => {
    if (!present || !list.data) return;
    const snapshot = summary(list.data);
    setPrevious(snapshot);
    try {
      if (snapshot.count) localStorage.setItem(cache, JSON.stringify(snapshot));
      else localStorage.removeItem(cache);
    } catch {
      /* An offline preview is optional. */
    }
  }, [cache, list.data, present]);
  const refresh = () => qc.invalidateQueries({ queryKey: ["agents.pins"] }, { cancelRefetch: false });
  const change = async (intent: ChangePin) => {
    if (!present || client.state !== "ready" || writing.current || qc.isFetching({ queryKey: keys[0] })) return;
    writing.current = true;
    try {
      await update.mutateAsync(intent);
    } catch (error) {
      useToasts.getState().push({
        tone: "danger",
        title:
          error instanceof RpcError
            ? messageText(error.code, error.detail, error.diagnosticId)
            : "관심 대상을 바꾸지 못했습니다. 현재 상태를 다시 확인하세요.",
      });
    } finally {
      writing.current = false;
      await refresh();
    }
  };
  return { present, busy: update.isPending, previous, list, change, refresh, online: state === "ready" };
}
function Updates() {
  useTopicInvalidation("agents.changed", keys, { paced: true });
  useTopicInvalidation("projects.changed", keys, { paced: true });
  useTopicInvalidation("runtime.changed", keys, { paced: true });
  return null;
}
function NoteUpdates() {
  const { client, qc } = useRpcSession();
  useEffect(() => {
    // The note index and primary SQLite store number their revisions independently.
    const paced = pacer(() => qc.invalidateQueries({ queryKey: ["agents.pins"] }));
    const listen = client.subscribe(
      "notes.changed",
      () => paced.changed(),
      () => paced.now(),
      { resyncOnSubscribe: true },
    );
    return () => {
      listen();
      paced.stop();
    };
  }, [client, qc]);
  return null;
}
export function InterestProvider({ children }: { children: ReactNode }) {
  const data = useInterests();
  const rows = data.list.data?.items;
  return (
    <Context.Provider value={data}>
      {rows?.some((row) => row.target.kind !== "note") && <Updates />}
      {rows?.some((row) => row.target.kind === "note") && <NoteUpdates />}
      {children}
    </Context.Provider>
  );
}

export function useInterestItems() {
  const data = useContext(Context);
  return (target: Target): MenuItem[] => {
    const t = targetFor(target);
    if (!data || !t) return [];
    const row = data.list.data?.items.find((item) => same(item.target, t));
    return [
      {
        label: row ? "관심 대상에서 해제" : "관심 대상에 고정",
        disabled: !data.present || data.busy,
        onSelect: () =>
          void data.change(row ? { action: "remove", target: t, version: row.version } : { action: "add", target: t }),
      },
    ];
  };
}

const names = { task: "작업", project: "프로젝트", note: "노트", run: "실행" };
const labels: Record<PinFactKind, string> = {
  question: "답할 일",
  result: "새 결과",
  failure: "실패",
  check: "검사",
  progress: "상태",
  file: "파일",
  note: "노트 수정",
};
const time = (ms: number) => new Date(ms).toLocaleString("ko-KR", { dateStyle: "short", timeStyle: "short" });

function Detail({ row }: { row: PinRow }) {
  const parent = useContext(Context)!;
  const query = useRpcQuery("agents.pin_detail", row.target, { refetchOnMount: "always", refetchOnWindowFocus: false });
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    return () => {
      const detail = box.current;
      if (detail?.contains(document.activeElement))
        detail.parentElement?.querySelector<HTMLButtonElement>("button[aria-expanded]")?.focus({ preventScroll: true });
    };
  }, []);
  const item = query.data;
  if (query.error || (item && item.version !== row.version)) {
    return (
      <div role="status">
        대상이 바뀌었거나 상태를 읽지 못했습니다.{" "}
        <Button
          size="sm"
          onClick={() => {
            void parent.refresh();
            void query.refetch();
          }}
        >
          다시 확인
        </Button>
      </div>
    );
  }
  if (!item) return <span role="status">현재 상태 확인 중…</span>;
  const ready = parent.present && !parent.busy && !query.isFetching;
  const { version, target, expect } = item;
  return (
    <div ref={box} className={s.detail} aria-busy={query.isFetching}>
      {query.isFetching && <span role="status">현재 상태 확인 중…</span>}
      <div className={s.meta}>
        마지막 확인 {time(item.seenMs)}
        {item.incomplete && " · 일부 기록 또는 파일을 확인할 수 없음"}
      </div>
      {item.missing ? (
        <span role="status">위치나 등록 상태를 확인해 주세요.</span>
      ) : !item.changes.length ? (
        <span>확인한 범위에서 바뀐 내용이 없습니다.</span>
      ) : (
        <ul>
          {item.changes.map((fact) => (
            <li key={fact.token}>
              <span className={s.tag} data-kind={fact.kind}>
                {labels[fact.kind]}
              </span>
              {fact.source && !same(fact.source, target) ? (
                <Button variant="ghost" size="sm" disabled={!ready} onClick={() => fact.source && show(fact.source)}>
                  {fact.label}
                </Button>
              ) : (
                <bdi>{fact.label}</bdi>
              )}
            </li>
          ))}
        </ul>
      )}
      <div className={s.actions}>
        {!item.missing && (
          <Button size="sm" disabled={!ready} onClick={() => show(target)}>
            열기
          </Button>
        )}
        <Button
          size="sm"
          aria-disabled={!ready}
          onClick={() => {
            if (ready) void query.refetch();
          }}
        >
          새로 고침
        </Button>
        {expect && (
          <Button
            size="sm"
            disabled={!ready}
            onClick={() => void parent.change({ action: "seen", target, version, expect })}
          >
            여기까지 확인
          </Button>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={!ready}
          onClick={() => void parent.change({ action: "remove", target, version })}
        >
          고정 해제
        </Button>
      </div>
    </div>
  );
}

function Interest({ row }: { row: PinRow }) {
  const [open, toggle] = useState(false);
  const key = useMemo(
    () =>
      row.changes
        .slice(0, 3)
        .map((item) => labels[item.kind])
        .join(" · "),
    [row],
  );
  const title = row.label || names[row.target.kind];
  return (
    <div className={s.item}>
      <button
        className={s.toggle}
        type="button"
        aria-expanded={open}
        aria-label={title + " 변경 보기"}
        onClick={() => toggle(!open)}
      >
        {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        <span className={s.meta}>{names[row.target.kind]}</span>
        <strong>{title}</strong>
        <span className={s.meta}>
          {row.missing ? "확인 불가" : key || (row.filesPending ? "파일 확인 가능" : "변경 없음")}
        </span>
        {!!row.changes.length && (
          <span className={s.count}>
            {row.changes.length}
            {row.incomplete ? "+" : ""}
          </span>
        )}
      </button>
      {open && (
        <Detail
          key={JSON.stringify([row.label, row.missing, row.incomplete, row.changes.map((c) => c.token)])}
          row={row}
        />
      )}
    </div>
  );
}

export function Interests() {
  const data = useContext(Context);
  const project = useCurrentProject((x) => x.id);
  const options = useInterestItems();
  if (!data) return null;
  const { list, previous, present, online } = data;
  const choice = project ? options({ kind: "source", projectId: project })[0] : undefined;
  if (!online || !list.data || list.error) {
    if (list.error && !previous?.count)
      return (
        <div role="status">
          {messageText(list.error.code, list.error.detail)}{" "}
          <Button size="sm" disabled={!online} onClick={() => void data.refresh()}>
            다시 확인
          </Button>
        </div>
      );
    if (!previous?.count) return null;
    return (
      <section aria-label="관심 대상" className={s.wrap}>
        <span role="status" className={s.meta}>
          고정 {previous.count}개 · 변경 {previous.changes}건 · {time(previous.time)} 기준 ·{" "}
          {online ? "갱신 중…" : "연결을 기다리는 중…"}
        </span>
        {list.error && (
          <Button size="sm" disabled={!online} onClick={() => void data.refresh()}>
            다시 확인
          </Button>
        )}
      </section>
    );
  }
  if (!list.data?.items.length && !choice) return null;
  return (
    <section aria-label="관심 대상" className={s.wrap}>
      <div className={s.head}>
        <h2>
          <Pin size={14} aria-hidden="true" />
          관심 대상
        </h2>
        {choice && (
          <Button size="sm" variant="ghost" disabled={choice.disabled} onClick={choice.onSelect}>
            현재 프로젝트 {choice.label}
          </Button>
        )}
      </div>
      {!present && (
        <div className={s.meta} role="status">
          {time(list.data.atMs)} 기준 · 갱신 중…
        </div>
      )}
      {list.data?.items.map((row) => (
        <Interest key={JSON.stringify([row.target.kind, row.target.id, row.version])} row={row} />
      ))}
    </section>
  );
}
