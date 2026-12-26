import { type ReactNode, useEffect, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { LogFilter, LogLine, LogSource, LogStream, RunOwner, SearchCursor } from "../../rpc/gen/rpc";
import { localizedError, messageFor } from "../../rpc/messages";
import { useRpcSession } from "../../rpc/RpcProvider";
import { Banner, Button } from "../../ui";
import { VirtualList } from "../../ui/VirtualList";
import { useKeptRef } from "../../workbench/kept";
import { SelectionMenu } from "../tools/transforms/SelectionMenu";
import { LogBody, type LogLocation } from "./LogBody";
import { useLogQuote } from "./LogQuoteTools";
import { LogSources } from "./LogSources";
import s from "./LogView.module.css";
import { useLogColors } from "./logColors";
import { type KeptLog, logKey, useKeptLog, useLogState } from "./logState";
import { followState, LOG_GAP, retainLogLines, sourceKey } from "./model";
import { ownerKey } from "./overview";
import { projectOf } from "./owner";
import { useLogLines } from "./useLogLines";

export interface LogViewProps {
  sources: LogSource[];
  fill?: boolean;
  paused?: boolean;
  extraTools?: ReactNode;
  /** Whose runs can be added; without an owner everybody's. */
  owner?: RunOwner;
  onPinSources?: (sources: LogSource[]) => void;
  /** The sources now shown; the reader can add to and remove from the ones given. */
  onSourcesChange?: (sources: LogSource[]) => void;
  onOpenLocation?: (location: LogLocation) => void | Promise<void>;
}
/** Why a file location did not open: the daemon's title or the opener's own words. */
function openFailure(error: unknown): string {
  const why = error instanceof RpcError ? messageFor(error.code, error.detail).title : localizedError(error, "");
  return `파일 위치를 열지 못했습니다. ${why}`.trimEnd();
}
interface SearchWindow {
  lines: LogLine[];
  next: SearchCursor | null;
  omitted: number;
  anchor: number;
}
export function LogView({ sources, ...options }: LogViewProps) {
  const identity = JSON.stringify(sources);
  const whose = options.owner ? ownerKey(options.owner) : "";
  return <LogSession key={`${whose}:${identity}`} sources={sources} {...options} />;
}
function LogSession({
  sources: initialSources,
  fill = false,
  paused,
  extraTools,
  owner,
  onOpenLocation,
  onPinSources,
  onSourcesChange,
}: LogViewProps) {
  const { client, state, generation } = useRpcSession();
  const { enabled: colors, toggle } = useLogColors();
  const [{ toolsOpen, sources, query, regex, stream, filter, follow }, patch] = useLogState(initialSources);
  useEffect(() => onSourcesChange?.(sources), [sources, onSourcesChange]);
  const [retry, setRetry] = useState(0);
  const kept = useKeptRef<KeptLog | undefined>("log-lines", undefined);
  const live = useLogLines(sources, filter, retry, kept, paused);
  const [search, setSearch] = useState<SearchWindow | null>(null);
  const place = useKeptLog(
    kept,
    {
      key: logKey(sources, filter),
      rows: live.lines,
      held: !!live.held,
      follow,
      searching: search !== null,
      replaces: sources.some((source) => source.kind === "run"),
    },
    () => patch({ follow: true }),
  );
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const searchRequest = useRef<{ controller: AbortController; id: number } | null>(null);
  const serial = useRef(0);
  const locationRequest = useRef(0);
  useEffect(
    () => () => {
      locationRequest.current += 1;
    },
    [],
  );
  const searchIdentity = JSON.stringify({ sources, query, regex, stream, generation, state });
  useEffect(() => {
    void searchIdentity;
    serial.current++;
    searchRequest.current?.controller.abort();
    searchRequest.current = null;
    setSearch(null);
    setSearching(false);
    setError(null);
    return () => {
      serial.current++;
      searchRequest.current?.controller.abort();
    };
  }, [searchIdentity]);
  const stopSearch = () => {
    serial.current++;
    searchRequest.current?.controller.abort();
    searchRequest.current = null;
    setSearching(false);
    setSearch(null);
  };
  const find = async (before?: SearchCursor) => {
    if (searchRequest.current || !sources.length || !query) return;
    const controller = new AbortController();
    const id = ++serial.current;
    searchRequest.current = { controller, id };
    setSearching(true);
    setError(null);
    try {
      const result = await client.call(
        "logs.search",
        {
          sources,
          query,
          regex,
          ...(before ? { before } : {}),
          limit: 200,
        },
        { signal: controller.signal },
      );
      if (serial.current !== id) return;
      // logs.search does not expose a stream filter; apply it to each returned page.
      const lines = result.items.filter((line) => !stream || line.stream === stream).reverse();
      setSearch((old) => {
        const previous = before ? old : null;
        const later = previous?.lines ?? [];
        const kept = retainLogLines(lines, later, "oldest");
        return {
          lines: kept,
          next: result.nextCursor,
          omitted: (previous?.omitted ?? 0) + lines.length + later.length - kept.length,
          // Show the requested page at the top. A filtered-out batch only advances the cursor.
          anchor: lines.length ? id : (previous?.anchor ?? id),
        };
      });
      patch({ follow: false });
    } catch {
      if (serial.current === id) setError("로그를 검색하지 못했습니다. 검색식과 소스를 확인해 주세요.");
    } finally {
      if (serial.current === id) {
        searchRequest.current = null;
        setSearching(false);
      }
    }
  };
  const openLocation = onOpenLocation
    ? (location: LogLocation) => {
        const own = ++locationRequest.current;
        try {
          void Promise.resolve(onOpenLocation(location)).catch((reason) => {
            if (locationRequest.current === own) setError(openFailure(reason));
          });
        } catch (reason) {
          if (locationRequest.current === own) setError(openFailure(reason));
        }
      }
    : undefined;
  const lines = search?.lines ?? live.lines;
  const quote = useLogQuote(lines, owner && projectOf(owner));
  const count = lines.reduce((total, row) => total + ("gap" in row ? 0 : 1), 0);
  const tools = (
    <>
      {extraTools}
      <LogSources
        sources={sources}
        owner={owner}
        onAdd={(source) => {
          if (!sources.some((s) => sourceKey(s) === sourceKey(source))) patch({ sources: [...sources, source] });
        }}
        onRemove={(source) => patch({ sources: sources.filter((s) => sourceKey(s) !== sourceKey(source)) })}
      />
      {onPinSources && (
        <Button size="sm" disabled={!sources.length} onClick={() => onPinSources(sources)}>
          하단 로그에 고정
        </Button>
      )}
      <form
        className={s.toolbar}
        onSubmit={(event) => {
          event.preventDefault();
          stopSearch();
          const next: LogFilter = {
            ...(query ? (regex ? { regex: query } : { text: query }) : {}),
            ...(stream ? { streams: [stream] } : {}),
          };
          setSearch(null);
          quote.selection.clear();
          patch({ filter: next, follow: true });
        }}
      >
        <input
          aria-label="로그 검색"
          placeholder="텍스트 또는 정규식"
          value={query}
          onChange={(event) => patch({ query: event.target.value })}
        />
        <label>
          <input type="checkbox" checked={regex} onChange={(event) => patch({ regex: event.target.checked })} />
          정규식
        </label>
        <select
          aria-label="스트림"
          value={stream}
          onChange={(event) => patch({ stream: event.target.value as LogStream | "" })}
        >
          <option value="">모든 스트림</option>
          <option value="stdout">stdout</option>
          <option value="stderr">stderr</option>
          <option value="system">system</option>
        </select>
        <Button type="submit" size="sm">
          필터 적용
        </Button>
        <Button
          size="sm"
          disabled={!sources.length || !query || searching || !live.connected}
          onClick={() => void find()}
        >
          지난 로그 검색
        </Button>
      </form>
      <Button size="sm" aria-pressed={!colors} onClick={toggle}>
        출력 색상 끄기
      </Button>
      {quote.button}
    </>
  );
  return (
    <section className={fill ? `${s.view} ${s.fill}` : s.view} aria-label="실행 로그">
      {!fill && tools}
      <div
        ref={quote.host}
        className={s.interior}
        data-has-lines={lines.length > 0}
        inert={fill && toolsOpen}
        onKeyDown={(event) => event.key === "Escape" && quote.selection.clear()}
      >
        <div
          className={s.feedback}
          role={fill ? "region" : undefined}
          aria-label={fill ? "로그 상태" : undefined}
          tabIndex={fill ? 0 : undefined}
        >
          {(error || live.error) && (
            <Banner
              tone="danger"
              actions={
                live.error ? (
                  <Button size="sm" onClick={() => setRetry((n) => n + 1)}>
                    다시 연결
                  </Button>
                ) : undefined
              }
            >
              {error ?? live.error}
            </Banner>
          )}
          {!sources.length && <p>로그 소스를 추가해 주세요.</p>}
          {!live.connected && <p role="status">데몬 연결을 기다리는 중입니다.</p>}
          {searching && <p role="status">로그 검색 중…</p>}
          {search && (
            <div className={s.toolbar}>
              <span>검색 결과 {search.lines.length}줄</span>
              {search.omitted > 0 && (
                <span role="status">
                  표시 한도로 최근 검색 결과 {search.omitted}줄을 숨겼습니다. 다시 검색하면 볼 수 있습니다.
                </span>
              )}
              {search.next && (
                <Button size="sm" disabled={searching} onClick={() => void find(search.next ?? undefined)}>
                  이전 결과
                </Button>
              )}
              <Button
                size="sm"
                onClick={() => {
                  stopSearch();
                  patch({ follow: true });
                }}
              >
                실시간 로그
              </Button>
            </div>
          )}
        </div>
        <SelectionMenu
          label="로그 선택 작업"
          className={s.selection}
          getSelection={quote.getSelection}
          items={quote.items}
        >
          <VirtualList
            key={search?.anchor ?? "live"}
            items={lines}
            follow={follow && search === null}
            label="로그 줄"
            startAt={search ? undefined : place.startAt}
            onTopChange={place.onTopChange}
            visible={quote.visible}
            onAtBottomChange={(atBottom) => patch({ follow: followState(follow, { type: "userScrolled", atBottom }) })}
            renderItem={(line) =>
              "gap" in line ? (
                <div className={`${s.row} ${s.gap}`}>{LOG_GAP}</div>
              ) : (
                <LogBody
                  line={line}
                  colors={colors}
                  onOpenLocation={openLocation}
                  picked={quote.selection.isPicked(line)}
                  handlers={quote.selection.handlers(line)}
                />
              )
            }
          />
        </SelectionMenu>
      </div>
      {quote.dialog}
      <div className={s.footer}>
        {fill && (
          <Button size="sm" aria-expanded={toolsOpen} onClick={() => patch({ toolsOpen: !toolsOpen })}>
            로그 도구
          </Button>
        )}
        <span>
          {search ? "검색 결과" : follow ? "따라가는 중" : "따라가기 멈춤"} · {count}줄
          {live.ended && !search ? " · 스트림 종료" : ""}
        </span>
        {!follow && !search && (
          <Button size="sm" onClick={() => patch({ follow: followState(false, { type: "follow" }) })}>
            맨 아래로
          </Button>
        )}
      </div>
      {fill && toolsOpen && <div className={s.toolsPanel}>{tools}</div>}
    </section>
  );
}
