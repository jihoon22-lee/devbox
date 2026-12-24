import type { ReactNode } from "react";
import type { LogLine, LogSource } from "../../rpc/gen/rpc";
import s from "./LogView.module.css";
import { logLocations } from "./logLocations";
import { ansiToSpans, sourceKey } from "./model";

// Both the live reader and logs.search use this suffix when clipping a record.
const daemonMarker = " [log line truncated]";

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
}: {
  line: LogLine;
  colors?: boolean;
  onOpenLocation?: (location: LogLocation) => void;
}) {
  // A single unusually long line must not create millions of DOM nodes.
  const limit = 32_768;
  const truncated = line.text.length > limit;
  const clipped = line.text.endsWith(daemonMarker);
  const bodyEnd = clipped ? line.text.length - daemonMarker.length : line.text.length;
  const spans = ansiToSpans(line.text.slice(0, Math.min(limit, bodyEnd)));
  const plain = spans.map((span) => span.text).join("");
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
  const stamp = line.ts
    .replace("T", " ")
    .replace(/(?:\.\d+)?Z$/, "")
    .slice(0, 19);
  return (
    <div className={s.row} title={sourceKey(line.src)}>
      <time className={s.time} dateTime={line.ts} title={line.ts}>
        {/* A narrow log shows the time of day alone; the full one stays in the title. */}
        <span className={s.date}>{stamp.slice(0, 11)}</span>
        {stamp.slice(11)}
        <span className={s.date}>{line.ts.endsWith("Z") ? " UTC" : line.ts.match(/[+-]\d{2}:\d{2}$/)?.[0]}</span>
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
