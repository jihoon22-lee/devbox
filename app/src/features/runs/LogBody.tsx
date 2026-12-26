import type { HTMLAttributes, ReactNode } from "react";
import type { LogLine, LogSource } from "../../rpc/gen/rpc";
import s from "./LogView.module.css";
import { logLocations } from "./logLocations";
import { ansiToSpans, sourceKey } from "./model";

// Both the live reader and logs.search use this suffix when clipping a record.
const daemonMarker = " [log line truncated]";
// A single unusually long line must not create millions of DOM nodes.
const limit = 32_768;

/** What a row shows of its line: without colour codes and other control characters. */
function parseLine(line: LogLine) {
  const truncated = line.text.length > limit;
  const clipped = line.text.endsWith(daemonMarker);
  const bodyEnd = clipped ? line.text.length - daemonMarker.length : line.text.length;
  // A cut through a surrogate pair must leave the same valid text in the row, quote and note.
  const shown = line.text.slice(0, Math.min(limit, bodyEnd)).replace(/\p{Surrogate}/gu, "\uFFFD");
  const spans = ansiToSpans(shown);
  return { spans, plain: spans.map((span) => span.text).join(""), truncated, clipped };
}

/** The line's text as the screen shows it, and as a quote takes it. */
export function shownText(line: LogLine): string {
  const { plain, truncated, clipped } = parseLine(line);
  return clipped && !truncated ? plain + daemonMarker : plain;
}

/** A note also keeps the warning shown on a row clipped for display. */
export function shownNoteText(line: LogLine): string {
  return shownText(line) + (line.text.length > limit ? " … (표시 길이 제한)" : "");
}

/** The time column in full: a narrow log hides the date and the zone. */
export function shownTime(ts: string) {
  const stamp = ts
    .replace("T", " ")
    .replace(/(?:\.\d+)?Z$/, "")
    .slice(0, 19);
  return {
    date: stamp.slice(0, 11),
    clock: stamp.slice(11),
    zone: ts.endsWith("Z") ? " UTC" : (ts.match(/[+-]\d{2}:\d{2}$/)?.[0] ?? ""),
  };
}

export interface LogLocation {
  path: string;
  line: number;
  column?: number;
  source: LogSource;
}
export function LogBody({
  line,
  colors = true,
  onOpenLocation,
  picked,
  handlers,
}: {
  line: LogLine;
  colors?: boolean;
  onOpenLocation?: (location: LogLocation) => void;
  picked?: boolean;
  handlers?: HTMLAttributes<HTMLDivElement>;
}) {
  const { spans, plain, truncated, clipped } = parseLine(line);
  const content: ReactNode[] = [];
  let spanIndex = 0;
  let spanStart = 0;
  // Consume styled intervals in order, so linking many diagnostics remains linear.
  const styled = (start: number, end: number) => {
    const parts: ReactNode[] = [];
    while (spanIndex < spans.length && spanStart < end) {
      const span = spans[spanIndex]!;
      const spanEnd = spanStart + span.text.length;
      const from = Math.max(start, spanStart);
      const to = Math.min(end, spanEnd);
      if (to > from) {
        parts.push(
          <span
            key={from}
            style={
              colors ? span.style : { fontWeight: span.style.fontWeight, textDecoration: span.style.textDecoration }
            }
          >
            {span.text.slice(from - spanStart, to - spanStart)}
          </span>,
        );
      }
      if (spanEnd > end) break;
      spanStart = spanEnd;
      spanIndex++;
    }
    return parts;
  };
  let start = 0;
  if (onOpenLocation) {
    for (const link of logLocations(plain, truncated || clipped)) {
      content.push(...styled(start, link.start));
      content.push(
        <button
          key={`location-${link.start}`}
          type="button"
          className={s.location}
          aria-label={link.label}
          onClick={() =>
            onOpenLocation({
              path: link.path,
              line: link.line,
              ...(link.column === undefined ? {} : { column: link.column }),
              source: line.src,
            })
          }
        >
          {styled(link.start, link.end)}
        </button>,
      );
      start = link.end;
    }
  }
  content.push(...styled(start, plain.length));
  const time = shownTime(line.ts);
  return (
    <div
      className={s.row}
      title={sourceKey(line.src)}
      data-source={sourceKey(line.src)}
      data-picked={picked || undefined}
      {...handlers}
    >
      <time className={s.time} dateTime={line.ts} title={line.ts}>
        {/* A narrow log shows the time of day alone; the full one stays in the title. */}
        <span className={s.date}>{time.date}</span>
        {time.clock}
        <span className={s.date}>{time.zone}</span>
      </time>
      <span className={s.stream}>{line.stream}</span>
      <span className={s.body}>
        {content}
        {clipped && !truncated && <span className={s.truncated}>{daemonMarker}</span>}
        {truncated && <span className={s.truncated}> … (표시 길이 제한)</span>}
      </span>
    </div>
  );
}
