import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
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
import { taskPlace, toolLabel } from "../model";
import s from "./History.module.css";
import { HistoryRow } from "./HistoryRow";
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

export function HistoryPage(): ReactNode {
  const input = useRef<HTMLInputElement>(null);
  const { key: paneKey, focusRequest, holdsFocus } = usePane();
  // In a pane only what the user just asked for brings the focus here: a tab seen again does not.
  useEffect(() => {
    if (paneKey === undefined || (focusRequest !== undefined && holdsFocus())) input.current?.focus();
  }, [paneKey, focusRequest, holdsFocus]);
  const [ask, setAsk] = useKept("history.ask", everything);
  const [composing, setComposing] = useState(false);
  const history = useHistory(useRested(ask, composing));
  const { rows, more, busy, error, answered } = history;
  const projects = useOptionalProjectData()?.data?.items;
  const profiles = useAgentSummary()?.profiles.data?.items;
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  const change = (part: Partial<HistoryAsk>) => setAsk((now) => ({ ...now, ...part }));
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
      </p>
      {rows.length > 0 && (
        <div className={s.list} aria-busy={busy}>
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
