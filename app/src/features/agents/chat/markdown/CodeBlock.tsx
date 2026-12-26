import type { Parser, Tree } from "@lezer/common";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "../../../../ui";
import { MoreButton } from "../CardButton";
import { CutMark } from "../CutMark";
import { cutText } from "../chatText";
import { useOpened } from "../opened";
import { SAID_MS, useSay } from "../Spoken";
import { FOLD_OVER } from "./cut";
import { codeParser, colouredPart, paint, parseCode, type Segment, tokenStyle } from "./highlight";
import s from "./Markdown.module.css";
import { own } from "./own";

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

interface Painted {
  parser?: Parser;
  code: string;
  parsed: string;
  tree?: Tree;
  groups: Segment[][];
}

/**
 * The code in groups of 50 lines. While it grows, the parse goes on from the last one and only the last two groups
 * are painted again. Once closed all is painted again: a comment that ends late recolours what stands before it.
 */
function usePainted(code: string, parser: Parser | undefined, open: boolean): Segment[][] {
  const last = useRef<Painted>(undefined);
  return useMemo(() => {
    const before = last.current;
    const earlier = before && before.parser === parser && code.startsWith(before.code) ? before : undefined;
    const parsed = parser ? colouredPart(code) : "";
    const tree = parser && parseCode(parser, parsed, earlier?.tree && { code: earlier.parsed, tree: earlier.tree });
    const groups = open ? (earlier?.groups.slice(0, -2) ?? []) : [];
    let from = 0;
    for (let index = 0; from <= code.length; index++) {
      let to = from - 1;
      for (let line = 0; line < GROUP && to < code.length; line++) {
        to = code.indexOf("\n", to + 1);
        if (to < 0) to = code.length;
      }
      // The newline after a group belongs to it.
      const end = Math.min(code.length, to + 1);
      if (index >= groups.length) groups.push(tree ? paint(tree, code, from, end) : [own(code.slice(from, end))]);
      from = to + 1;
    }
    last.current = { parser, code, parsed, tree, groups };
    return groups;
  }, [code, parser, open]);
}

const Group = memo(function Group({ segments }: { segments: Segment[] }) {
  return (
    <span>
      {segments.map((segment, index) =>
        typeof segment === "string" ? (
          segment
        ) : (
          <span key={index} className={segment.classes} style={tokenStyle(segment.classes)}>
            {segment.text}
          </span>
        ),
      )}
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

export function CodeBlock({ info, code, open, keep }: { info: string; code: string; open: boolean; keep: string }) {
  const language = languageOf(info);
  const lines = useMemo(() => code.split("\n"), [code]);
  const [expanded, setExpanded] = useOpened(keep, false);
  // A block that grew on screen does not fold under the reader.
  const grew = useRef(false);
  if (open) grew.current = true;
  const long = lines.length > FOLD_OVER;
  useEffect(() => {
    if (open && long && !expanded) setExpanded(true);
  }, [open, long, expanded, setExpanded]);
  const folded = long && !expanded && !grew.current;
  const visible = useMemo(() => (folded ? lines.slice(0, FOLDED).join("\n") : code), [folded, lines, code]);
  const groups = usePainted(visible, useParser(language), open);
  return (
    <div className={s.block}>
      <div className={s.head}>
        <span>{language}</span>
        <Copy text={code} />
      </div>
      <pre className={s.pre}>
        {groups.map((segments, index) => (
          <Group key={index} segments={segments} />
        ))}
      </pre>
      {folded && (
        <>
          <CutMark>{cutText("처음", FOLDED, lines.length - FOLDED)}</CutMark>
          <MoreButton onClick={() => setExpanded(true)}>모두 보기 ({lines.length}줄)</MoreButton>
        </>
      )}
    </div>
  );
}
