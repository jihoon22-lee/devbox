import { type ReactNode, useEffect, useId, useMemo, useRef, useState } from "react";
import type { AgentHistoryEntry } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { Button, ErrorState } from "../../../ui";
import { VirtualList } from "../../../ui/VirtualList";
import { useKept, useKeptRef } from "../../../workbench/kept";
import { usePane } from "../../../workbench/pane";
import { useOptionalProjectData } from "../../projects/ProjectData";
import { useAgentSummary } from "../AgentData";
import { PlaceSelect, ToolSelect } from "../AgentFilterBar";
import { IMPORT, SEARCH_CHARS } from "../limits";
import { taskPlace, toolLabel } from "../model";
import { ImportDialog } from "../past/ImportDialog";
import { DeleteHistory } from "./DeleteHistory";
import s from "./History.module.css";
import { HistoryRow } from "./HistoryRow";
import { inOneLine, questionText } from "./historyText";
import { type HistoryAsk, useHistory } from "./useHistory";

const REST_MS = 120;
const everything: HistoryAsk = { text: "", profile: "", place: "" };
/** As the lines of a row add up in `History.module.css`: without and with what was found. */
const ROW = 54;
const FOUND_ROW = 72;
const rowId = (entry: AgentHistoryEntry) => entry.id;

/**
 * What is asked for, once the typing rests. The last syllable of a word stays open until the next key, so an open one
 * is asked as well, after a rest that is longer than what lies between the keys of one.
 */
function useRested(ask: HistoryAsk, composing: boolean): HistoryAsk {
  const [rested, setRested] = useState(ask);
  useEffect(() => {
    const timer = setTimeout(() => setRested(ask), composing ? 400 : REST_MS);
    return () => clearTimeout(timer);
  }, [ask, composing]);
  return rested;
}

/** Drawn with the last row, so the end of the list is near. */
function ReadOn({ more, onMore }: { more: boolean; onMore(): void }): null {
  // biome-ignore lint/correctness/useExhaustiveDependencies: once for each page there is to read.
  useEffect(() => {
    if (more) onMore();
  }, [more]);
  return null;
}

/** What the page says when it has no rows, or may miss some. */
function noteOf({ rows, filling, answered, error }: ReturnType<typeof useHistory>): string {
  if (filling) return "지난 대화를 준비하는 중이라 아직 찾지 못한 것이 있을 수 있습니다.";
  if (rows.length || error) return "";
  if (!answered) return "지난 대화를 불러오는 중…";
  // Of the question that was answered, not of the one that is being typed.
  const { text, ...chosen } = answered;
  if (text) return "맞는 지난 대화가 없습니다. 명령과 도구의 출력은 찾지 않습니다.";
  const narrowed = Object.values(chosen).some((value) => value !== undefined);
  return narrowed ? "맞는 지난 대화가 없습니다." : "끝낸 에이전트 작업이 여기에 모입니다.";
}

/** Chooses among the rows that were read, and deletes what is chosen. */
function Chosen({
  rows,
  locked,
  scope,
  chosen,
  onChoose,
}: {
  rows: AgentHistoryEntry[];
  scope: string;
  locked: boolean;
  /** Of `rows`. */
  chosen: AgentHistoryEntry[];
  onChoose(next: (now: string[]) => string[]): void;
}) {
  const id = useId();
  const [asked, setAsked] = useState<AgentHistoryEntry[]>();
  const [gone, setGone] = useState(0);
  const choose = (ids: string[]) => {
    setGone(0);
    onChoose(() => ids);
  };
  // Also without a row: what was just deleted is said here, and the focus is here.
  if (!rows.length && !gone && !asked) return null;
  const none = chosen.length ? {} : { "aria-disabled": true, "aria-describedby": `${id}-none` };
  return (
    <div role="group" aria-label="기록 선택" className={s.choose}>
      <Button
        size="sm"
        aria-disabled={locked || !rows.length || undefined}
        onClick={() => !locked && rows.length && choose(rows.map(rowId))}
      >
        보이는 것 모두 고르기
      </Button>
      <Button size="sm" {...none} onClick={() => chosen.length && choose([])}>
        선택 해제
      </Button>
      <Button
        size="sm"
        variant="danger"
        {...none}
        onClick={() => {
          if (!chosen.length) return;
          setGone(0);
          setAsked(chosen);
        }}
      >
        기록 지우기
      </Button>
      <span aria-live="polite">
        {gone > 0 && <span>{gone}개의 기록을 지웠습니다.</span>}{" "}
        {chosen.length ? <span>{chosen.length}개 선택</span> : <span id={`${id}-none`}>지울 기록을 선택하세요.</span>}
      </span>
      {asked && (
        <DeleteHistory
          items={asked}
          scope={scope}
          onClose={() => setAsked(undefined)}
          onDeleted={(ids) => {
            const deleted = new Set(ids);
            setGone((count) => count + ids.length);
            onChoose((now) => now.filter((each) => !deleted.has(each)));
          }}
        />
      )}
    </div>
  );
}

export function HistoryPage({ allowImport = IMPORT }: { allowImport?: boolean } = {}): ReactNode {
  const [importing, setImporting] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const { key: paneKey, focusRequest, holdsFocus } = usePane();
  // In a pane only what the user just asked for brings the focus here: a tab seen again does not.
  useEffect(() => {
    if (paneKey === undefined || (focusRequest !== undefined && holdsFocus())) input.current?.focus();
  }, [paneKey, focusRequest, holdsFocus]);
  const [ask, setAsk] = useKept("history.ask", everything);
  const [composing, setComposing] = useState(false);
  const rested = useRested(ask, composing);
  const history = useHistory(rested);
  const { rows, more, busy, error, answered } = history;
  const locked = busy || !answered || rested !== ask;
  const projects = useOptionalProjectData()?.data?.items;
  const profiles = useAgentSummary()?.profiles.data?.items;
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const change = (part: Partial<HistoryAsk>) => {
    setSelection({ question, ids: [] });
    setAsk((now) => ({ ...now, ...part }));
  };
  const day = (name: "from" | "to", label: string) => (
    <label>
      {label} <input type="date" value={ask[name] ?? ""} onChange={(event) => change({ [name]: event.target.value })} />
    </label>
  );
  // A tab that was hidden comes back to its row; the rows of another question start at the first one.
  const question = JSON.stringify(answered);
  const top = useKeptRef("history.top", { question, index: 0 });
  const startAt = useMemo(
    () => ({ index: top.current.question === question ? top.current.index : 0 }),
    [top, question],
  );
  const rowHeight = answered?.text ? FOUND_ROW : ROW;
  const [selection, setSelection] = useKept("history.chosen", { question, ids: [] as string[] });
  const marked = useMemo(
    () => new Set(!locked && selection.question === question ? selection.ids : []),
    [locked, selection, question],
  );
  const setKept = (next: (ids: string[]) => string[]) => {
    if (!locked) setSelection((now) => ({ question, ids: next(now.question === question ? now.ids : []) }));
  };
  const place = answered?.place;
  const scope = [
    place?.kind === "project"
      ? (projects?.find((p) => p.id === place.projectId)?.name ?? place.projectId)
      : place
        ? "프로젝트 없음"
        : "모든 위치",
    answered?.profile && toolLabel(profiles, answered.profile),
    ask.from && ask.from + "부터",
    ask.to && ask.to + "까지",
    answered?.text && "찾는 말 “" + answered.text + "”",
  ]
    .filter(Boolean)
    .join(" · ");
  const chosen = useMemo(() => rows.filter((row) => marked.has(row.id)), [rows, marked]);
  const message = error && messageFor(error.code, error.detail);
  return (
    <div className={s.page}>
      <div className={s.ask}>
        <input
          ref={input}
          type="search"
          className={s.words}
          aria-label="찾는 말"
          placeholder="제목, 지시, 답에서 찾기"
          value={ask.text}
          onChange={(event) => change({ text: event.target.value })}
          onCompositionStart={() => setComposing(true)}
          onCompositionEnd={() => setComposing(false)}
        />
        {allowImport && (
          <Button
            size="sm"
            onPointerDown={(event) => {
              if (composing) event.preventDefault();
            }}
            onClick={() => !composing && setImporting(true)}
          >
            대화 가져오기
          </Button>
        )}
        {allowImport && importing && <ImportDialog onClose={() => setImporting(false)} />}
        <ToolSelect
          value={ask.profile}
          profiles={profiles}
          used={rows.map((row) => row.profile)}
          onChange={(profile) => change({ profile })}
        />
        <PlaceSelect value={ask.place} onChange={(place) => change({ place })} />
        <div role="group" aria-label="기간" className={s.days}>
          {day("from", "처음 날")}
          {day("to", "마지막 날")}
        </div>
      </div>
      <p role="status" className={s.note}>
        {noteOf(history)}
        {!composing && [...ask.text.trim()].length > SEARCH_CHARS && (
          <span>
            {" "}
            처음 {SEARCH_CHARS}자만 찾습니다. 찾는 말 “{inOneLine(questionText(ask.text))}”
          </span>
        )}
      </p>
      <Chosen
        key={JSON.stringify([ask, answered?.place])}
        scope={inOneLine(scope)}
        locked={locked}
        rows={rows}
        chosen={chosen}
        onChoose={setKept}
      />
      {rows.length > 0 && (
        <div className={s.list} aria-busy={locked}>
          <VirtualList
            key={rowHeight}
            label="지난 대화"
            items={rows}
            itemKey={rowId}
            rowHeight={rowHeight}
            startAt={startAt}
            onTopChange={(index) => {
              top.current = { question, index };
            }}
            renderItem={(entry, index) => (
              <>
                <HistoryRow
                  entry={entry}
                  place={taskPlace(entry, projects, home)}
                  tool={toolLabel(profiles, entry.profile)}
                  disabled={locked}
                  ordinal={index + 1}
                  chosen={marked.has(entry.id)}
                  onChoose={(id, on) => setKept((now) => (on ? [...now, id] : now.filter((each) => each !== id)))}
                />
                {index === rows.length - 1 && <ReadOn more={more} onMore={history.loadMore} />}
              </>
            )}
          />
        </div>
      )}
      {error && message && (
        <ErrorState
          title={message.title}
          diagnosticId={error.diagnosticId}
          action={<Button onClick={history.retry}>다시 시도</Button>}
        />
      )}
    </div>
  );
}
