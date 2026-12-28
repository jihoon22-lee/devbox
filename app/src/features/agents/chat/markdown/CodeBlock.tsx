import type { Parser, Tree } from "@lezer/common";
import { memo, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "../../../../ui";
import { MoreButton } from "../CardButton";
import { CutMark } from "../CutMark";
import { cutText } from "../chatText";
import { useOpened } from "../opened";
import { SAID_MS, useSay } from "../Spoken";
import { firstLines, lineCount } from "./codeLines";
import { FOLD_OVER } from "./cut";
import { deferredParts } from "./deferredParts";
import { codeParser, colouredPart, paint, parseCode, type Segment, tokenStyle } from "./highlight";
import s from "./Markdown.module.css";
import { hasPrefix, own } from "./own";
import type { Block } from "./read";

const FOLDED = 30;
const GROUP = 50;

/** The language of a fence: the first word of the text behind it. */
const languageOf = (info: string) => (/^[^\s,{]*/.exec(info)?.[0] ?? "").slice(0, 40);

/** Undefined until the parser of this language has been loaded, and when there is none. */
function useParser(language: string): Parser | undefined {
  const [loaded, setLoaded] = useState<{ language: string; parser: Parser }>();
  useEffect(() => {
    if (!language) return;
    let gone = false;
    codeParser(language).then(
      (parser) => {
        if (!gone && parser) setLoaded({ language, parser });
      },
      // Without its parser the code is shown without colour.
      () => {},
    );
    return () => {
      gone = true;
    };
  }, [language]);
  return loaded?.language === language ? loaded.parser : undefined;
}

interface Lines {
  end: number;
  rows: number;
  width: number;
  segments: Segment[];
}

interface Painted {
  open: boolean;
  parser?: Parser;
  code: string;
  parsed: string;
  tree?: Tree;
  groups: Lines[];
}

/** An unchanged long block can return with its colours. Drop this when the parsed source goes away. */
const remembered = new WeakMap<Block, Painted>();

/**
 * The code in groups of 50 lines. While it grows, the parse goes on from the last one and only the last two groups
 * are painted again. Once closed all is painted again: a comment that ends late recolours what stands before it.
 */
function usePainted(code: string, parser: Parser | undefined, open: boolean, saved?: Painted): Painted {
  const last = useRef<Painted | undefined>(saved);
  return useMemo(() => {
    const before = last.current;
    const earlier = before && before.parser === parser && hasPrefix(code, before.code) ? before : undefined;
    if (earlier && earlier.code === code && earlier.open === open) return earlier;
    // Once beyond the highlight limit, new text cannot change the prefix the parser gets.
    const capped = earlier && earlier.parsed.length < earlier.code.length;
    const parsed = parser ? (capped ? earlier.parsed : colouredPart(code)) : "";
    const tree = parser && parseCode(parser, parsed, earlier?.tree && { code: earlier.parsed, tree: earlier.tree });
    const groups = open || !parser ? (earlier?.groups.slice(0, -2) ?? []) : [];
    let from = groups.at(-1)?.end ?? 0;
    while (from <= code.length) {
      let to = from;
      let width = 0;
      let rows = 0;
      for (; rows < GROUP && to < code.length; rows++) {
        const newline = code.indexOf("\n", to);
        const end = newline < 0 ? code.length : newline;
        width = Math.max(width, end - to);
        to = end + 1;
      }
      // Keep the trailing newline in the text. A final group may be empty after exactly 50 lines.
      const end = Math.min(code.length, to);
      groups.push({ end, rows, width, segments: tree ? paint(tree, code, from, end) : [own(code.slice(from, end))] });
      if (rows < GROUP) break;
      from = to;
    }
    last.current = { open, parser, code, parsed, tree, groups };
    return last.current;
  }, [code, parser, open]);
}

/** Text remains in the pre for find, selection and copying even when the colours are off screen. */
const Group = memo(function Group({
  group: { segments, rows, width },
  defer,
}: {
  group: Lines;
  defer?: ReturnType<typeof deferredParts>;
}) {
  // A code fence may cross the threshold while its earlier tokens are selected.
  // Only the observer can safely switch an existing group to plain text.
  const [visible, setVisible] = useState(!defer);
  if (!defer && !visible) setVisible(true);
  const watch = useCallback(
    (part: HTMLSpanElement | null) => {
      if (part) return defer?.(part, (active) => setVisible(active));
    },
    [defer],
  );
  const simple = segments.length === 1 && typeof segments[0] === "string" ? segments[0] : undefined;
  return (
    <span
      className={s.lines}
      ref={defer && simple === undefined ? watch : undefined}
      style={{ containIntrinsicSize: `auto ${width}ch auto ${rows}lh` }}
    >
      {simple ??
        (defer && !visible
          ? segments.map((segment) => (typeof segment === "string" ? segment : segment.text)).join("")
          : segments.map((segment, index) =>
              typeof segment === "string" ? (
                segment
              ) : (
                <span key={index} className={segment.classes} style={tokenStyle(segment.classes)}>
                  {segment.text}
                </span>
              ),
            ))}
    </span>
  );
});

export function Copy({
  text,
  label = "복사",
  className,
  onFail,
}: {
  /** A function: made only when it is asked for. */
  text: string | (() => string);
  label?: string;
  className?: string;
  /** Says that it failed, in place of the button. */
  onFail?(): void;
}) {
  const say = useSay();
  const [said, setSaid] = useState<string>();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    let now: string | undefined = "복사했습니다";
    try {
      await navigator.clipboard.writeText(typeof text === "string" ? text : text());
    } catch {
      onFail?.();
      now = onFail ? undefined : "복사하지 못했습니다";
    }
    setSaid(now);
    if (now) say(now);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setSaid(undefined), SAID_MS);
  };
  return (
    <Button size="sm" className={className} onClick={() => void copy()}>
      {said ?? label}
    </Button>
  );
}

export function CodeBlock({
  info,
  code,
  open,
  keep,
  source,
}: {
  info: string;
  code: string;
  open: boolean;
  keep: string;
  source?: Block;
}) {
  const language = languageOf(info);
  const [expanded, setExpanded] = useOpened(keep, false);
  // A block that grew on screen does not fold under the reader.
  const grew = useRef(false);
  if (open) grew.current = true;
  const countAll = !open && !expanded && !grew.current;
  const lines = useMemo(() => lineCount(code, countAll ? Infinity : FOLD_OVER + 1), [code, countAll]);
  const long = lines > FOLD_OVER;
  useEffect(() => {
    if (open && long && !expanded) setExpanded(true);
  }, [open, long, expanded, setExpanded]);
  const folded = long && !expanded && !grew.current;
  const visible = useMemo(() => (folded ? firstLines(code, FOLDED) : code), [folded, code]);
  const saved = source && remembered.get(source);
  const loaded = useParser(saved?.parser ? "" : language);
  const parser = saved?.parser ?? loaded;
  const painted = usePainted(visible, parser, open, saved);
  const { groups } = painted;
  useEffect(() => {
    if (source && painted.groups.length > 4) remembered.set(source, painted);
  }, [source, painted]);
  // Reserve the lazy groups before the async parser arrives, without observing uncoloured text.
  const many = !!language && groups.length > 4 && typeof IntersectionObserver !== "undefined";
  const defer = useMemo(() => (many ? deferredParts() : undefined), [many]);
  return (
    <div className={s.block}>
      <div className={s.head}>
        <span>{language}</span>
        <Copy text={code} />
      </div>
      <pre className={s.pre}>
        {groups.map((group, index) => (
          <Group key={index} group={group} defer={defer} />
        ))}
      </pre>
      {folded && (
        <>
          <CutMark>{cutText("처음", FOLDED, lines - FOLDED)}</CutMark>
          <MoreButton onClick={() => setExpanded(true)}>모두 보기 ({lines}줄)</MoreButton>
        </>
      )}
    </div>
  );
}
