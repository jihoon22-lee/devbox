// Draws the inside of a paragraph, a heading or a cell. The text comes from a tool: elements are made, never HTML.
import type { SyntaxNode } from "@lezer/common";
import { decodeHTMLStrict } from "entities";
import { Fragment, isValidElement, type ReactNode } from "react";
import { openExternal } from "../../../../shell/external";
import { useToasts } from "../../../../ui";
import { namesHost, paths, target, wholePath } from "./links";
import s from "./Markdown.module.css";
import { type Refs, name as refName } from "./read";

export interface Draw {
  /** The source the offsets of the nodes are in. */
  text: string;
  refs: Refs;
  onPath?: (path: string, line?: number) => void;
  /** Inside the text of a link: nothing else to press. */
  inLink?: boolean;
  table?: boolean;
  /** Only when locating a character in a paragraph that was read before formatting. */
  trace?(part: ReactNode, from: number, to: number): void;
}

/** Deeper than this everything is shown as characters. */
export const DEPTH = 64;

/** Characters that turn the direction of the text around, which could hide where a link goes. */
const BIDI = /[\u202a-\u202e\u2066-\u2069]/g;

/** Every kind of blank and line break, which in the text of a link could push where it leads out of sight. */
const BLANKS = /[\s\u0085]+/g;
/** A wider label is cut in the middle when the host or the path follows it: two lines of a narrow pane. */
const LABEL = 80;
const HEAD = 50;

const oneLine = (text: string) => text.replace(BIDI, "").replace(BLANKS, " ");

const shown = (text: string, draw: Draw) => (draw.inLink ? oneLine(text) : text);

/** The characters a drawn label shows. */
function textOf(node: ReactNode): string {
  if (typeof node === "string") return node;
  if (Array.isArray(node)) return node.map(textOf).join("");
  return isValidElement<{ children?: ReactNode }>(node) ? textOf(node.props.children) : "";
}

/** Columns, roughly: Hangul, CJK and the symbols after them are twice as wide as Latin letters. */
const columns = (character: string) => ((character.codePointAt(0) as number) < 0x1100 ? 1 : 2);

/** How many of `characters` fit into `room` columns. */
function fitting(characters: string[], room: number): number {
  let count = 0;
  for (let used = 0; count < characters.length; count++) {
    used += columns(characters[count] as string);
    if (used > room) break;
  }
  return count;
}

/** A label with something to follow it: short enough that what follows stays in sight. */
function short(label: ReactNode): { label: ReactNode; whole?: string } {
  const whole = textOf(label);
  const characters = [...whole];
  if (fitting(characters, LABEL) === characters.length) return { label };
  const head = characters.slice(0, fitting(characters, HEAD)).join("");
  const end = fitting([...characters].reverse(), LABEL - HEAD - 1);
  return { label: `${head}…${characters.slice(characters.length - end).join("")}`, whole };
}

/** An address as CommonMark reads it: without its brackets, escapes and entities. */
const address = (source: string) =>
  decodeHTMLStrict(source.replace(/^<(.*)>$/s, "$1").replace(/\\([!-/:-@[-`{-~])/g, "$1"));

/** Text between the nodes, with the file paths in it as buttons. */
function words(text: string, draw: Draw): ReactNode {
  const { onPath } = draw;
  if (draw.inLink || !onPath) return shown(text, draw);
  return paths(text).map((part, index) =>
    typeof part === "string" ? (
      part
    ) : (
      <button key={index} type="button" className={s.path} data-selectable onClick={() => onPath(part.path, part.line)}>
        {part.text}
      </button>
    ),
  );
}

/** What leads to `url`, showing `label`. `literal`: the label is the address, drawn as these characters. */
function reference(url: string, label: ReactNode, literal: string | undefined, draw: Draw): ReactNode {
  const to = target(url);
  if (to.kind === "web") {
    const open = () =>
      void openExternal(to.href).catch(() =>
        useToasts.getState().push({ tone: "danger", title: "브라우저를 열지 못했습니다", body: to.href }),
      );
    /* An address says where it leads only if its authority is exactly the host that is opened. */
    const bare = literal !== undefined && namesHost(literal, to.host);
    const cut: { label: ReactNode; whole?: string } = bare ? { label } : short(label);
    return (
      // No href: a window that went to it would leave the app.
      <a
        role="link"
        data-selectable
        tabIndex={0}
        className={s.link}
        title={cut.whole === undefined ? to.href : `${to.href}\n${cut.whole}`}
        onClick={open}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.repeat) open();
        }}
      >
        <bdi>{cut.label}</bdi>
        {!bare && (
          <span className={s.host}>
            {" "}
            (<bdi>{to.host}</bdi>)
          </span>
        )}
      </a>
    );
  }
  if (to.kind !== "path")
    return (
      <span title={url}>
        <bdi>{label}</bdi>
      </span>
    );
  // A label that names another path: where the link leads is said, as the host of a web link is.
  const other = paths(textOf(label)).some((part) => typeof part !== "string" && part.path !== to.path);
  const cut: { label: ReactNode; whole?: string } = other ? short(label) : { label };
  const content = (
    <>
      <bdi>{cut.label}</bdi>
      {other && (
        <span className={s.host}>
          {" "}
          (<bdi>{oneLine(to.path)}</bdi>)
        </span>
      )}
    </>
  );
  const title = cut.whole === undefined ? url : `${url}\n${cut.whole}`;
  const { onPath } = draw;
  if (!onPath) return <span title={title}>{content}</span>;
  return (
    <button type="button" className={s.path} data-selectable title={title} onClick={() => onPath(to.path, to.line)}>
      {content}
    </button>
  );
}

/** An address shown as itself. */
function itself(url: string, draw: Draw): ReactNode {
  const drawn = oneLine(url);
  return reference(url, drawn, drawn === url ? drawn : undefined, draw);
}

/** A link or an image. Without an address and without a definition it stays as it was typed. */
function link(node: SyntaxNode, draw: Draw, depth: number): ReactNode {
  const [open, close, paren] = node.getChildren("LinkMark");
  if (!open || !close) return words(draw.text.slice(node.from, node.to), draw);
  const inner = draw.text.slice(open.to, close.from);
  // A URL inside the text is not where the link goes.
  const url = node.getChildren("URL").find((found) => found.from >= close.to);
  let to: string | undefined = url ? address(draw.text.slice(url.from, url.to)) : "";
  if (!url && !paren) {
    const label = node.getChild("LinkLabel");
    const own = label && label.to - label.from > 2 ? draw.text.slice(label.from + 1, label.to - 1) : inner;
    const found = draw.refs.get(refName(own));
    if (found === undefined) return inline(node, draw, depth, node.from, node.to, true);
    to = address(found);
  }
  if (node.name === "Image") {
    const label = `이미지: ${oneLine(inner)}`;
    return draw.inLink ? label : reference(to, label, undefined, draw);
  }
  // A label that is the address is drawn as its characters: read as Markdown it could name another site.
  if (inner === to) {
    const label = itself(to, draw);
    draw.trace?.(label, open.to, close.from);
    return label;
  }
  return reference(to, inline(node, { ...draw, inLink: true }, depth, open.to, close.from), undefined, draw);
}

function element(node: SyntaxNode, draw: Draw, depth: number, typed: boolean): ReactNode {
  const source = () => draw.text.slice(node.from, node.to);
  if (typed && (node.name === "LinkMark" || node.name === "LinkLabel")) return shown(source(), draw);
  if (depth > DEPTH) return shown(source(), draw);
  switch (node.name) {
    case "Emphasis":
      return <em>{inline(node, draw, depth)}</em>;
    case "StrongEmphasis":
      return <strong>{inline(node, draw, depth)}</strong>;
    case "Strikethrough":
      return <del>{inline(node, draw, depth)}</del>;
    case "HardBreak":
      return draw.inLink ? " " : <br />;
    case "Escape":
      return shown(draw.text.slice(node.from + 1, node.to), draw);
    case "Entity":
      return shown(decodeHTMLStrict(source()), draw);
    case "InlineCode": {
      const marks = node.getChildren("CodeMark");
      let code = draw.text.slice(marks[0]?.to ?? node.from, marks.at(-1)?.from ?? node.to).replace(/\r?\n/g, " ");
      if (draw.table) code = code.replace(/\\\|/g, "|");
      const drawn = <code className={s.code}>{shown(code, draw)}</code>;
      draw.trace?.(drawn, marks[0]?.to ?? node.from, marks.at(-1)?.from ?? node.to);
      const { onPath } = draw;
      const found = !draw.inLink && onPath ? wholePath(code) : undefined;
      if (!found || !onPath) return drawn;
      return (
        <button type="button" className={s.path} data-selectable onClick={() => onPath(found.path, found.line)}>
          {drawn}
        </button>
      );
    }
    case "Link":
    case "Image":
      return link(node, draw, depth);
    case "Autolink":
    case "URL": {
      const url = node.name === "URL" ? node : node.getChild("URL");
      if (!url) return shown(source(), draw);
      const found = draw.text.slice(url.from, url.to);
      if (draw.inLink) return shown(found, draw);
      return itself(found, draw);
    }
    case "LinkTitle":
    case "TaskMarker":
      return null;
    default:
      // The marks are not drawn. HTML and whatever else is unknown are the characters.
      return node.name.endsWith("Mark") ? null : shown(source(), draw);
  }
}

/** The inline content of a block, without the blanks around it. */
export function content(node: SyntaxNode, place: Draw, depth: number): ReactNode {
  const marks = node.getChildren("HeaderMark");
  let from = node.from;
  let to = node.to;
  const first = marks[0];
  if (first?.from === from) from = first.to;
  const last = marks.at(-1);
  if (last && last.from > from && last.to === to) to = last.from;
  const task = node.getChild("TaskMarker");
  if (task) from = task.to;
  while (from < to && /\s/.test(place.text.charAt(from))) from++;
  while (to > from && /\s/.test(place.text.charAt(to - 1))) to--;
  return inline(node, place, depth, from, to);
}

/** The text and nodes of `node` between `from` and `to`. `typed`: the brackets of a link are characters. */
export function inline(
  node: SyntaxNode,
  draw: Draw,
  depth: number,
  from = node.from,
  to = node.to,
  typed = false,
): ReactNode[] {
  const out: ReactNode[] = [];
  let at = from;
  const text = (end: number) => {
    if (end <= at) return;
    const part = <Fragment key={`t${at}`}>{words(draw.text.slice(at, end), draw)}</Fragment>;
    draw.trace?.(part, at, end);
    out.push(part);
  };
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (child.from < from || child.to > to) continue;
    text(child.from);
    const part = <Fragment key={child.from}>{element(child, draw, depth + 1, typed)}</Fragment>;
    draw.trace?.(part, child.from, child.to);
    out.push(part);
    at = child.to;
  }
  text(to);
  return out;
}

/** Locate the requested character within one rendered token. */
function tokenOffset(raw: string, inner: number, visible: string) {
  if (!visible) return 0;
  if (raw === visible) return inner;
  if (raw.replace(/\r?\n/g, " ") === visible) return raw.slice(0, inner).replace(/\r?\n/g, " ").length;
  if (oneLine(raw) === visible) return oneLine(raw.slice(0, inner)).length;
  const from = raw.indexOf(visible);
  if (from >= 0 && from === raw.lastIndexOf(visible)) return Math.min(visible.length - 1, Math.max(0, inner - from));
  // A delimiter, an entity, or a hidden link destination has only its displayed boundary.
  return inner === 0 ? 0 : visible.length - 1;
}

/**
 * Replay just the inline renderer for the requested block. The innermost fragment containing
 * the source character tells us which occurrence of repeated words was being read. Hostnames,
 * decoded entities and neighbouring links contribute their actual rendered lengths.
 */
export function inlineOffset(node: SyntaxNode, text: string, refs: Refs, at: number, visible: string): number {
  if (!visible || at <= node.from) return 0;
  if (at < node.to && node.to - node.from === visible.length && text.startsWith(visible, node.from))
    return at - node.from;
  const spans = new Map<ReactNode, { from: number; to: number }>();
  let preceding = false;
  const trace = (part: ReactNode, from: number, to: number) => {
    if (to <= at) preceding = true;
    if (from <= at && at < to) spans.set(part, { from, to });
  };
  let output = "";
  let offset: number | undefined;
  const visit = (part: ReactNode) => {
    if (typeof part === "string") output += part;
    else if (Array.isArray(part)) part.forEach(visit);
    else if (isValidElement<{ children?: ReactNode }>(part)) {
      const start = output.length;
      visit(part.props.children);
      const span = spans.get(part);
      if (span && offset === undefined)
        offset = start + tokenOffset(text.slice(span.from, span.to), at - span.from, output.slice(start));
    }
  };
  visit(content(node, { text, refs, trace }, 0));
  // The DOM can have changed since the parse. Never apply an offset from a different rendering.
  if (output !== visible) return 0;
  // The shared renderer trims whitespace and heading marks before making any fragments.
  const last = visible.length - 1;
  const found = Math.min(last, offset ?? (preceding ? last : 0));
  return found && visible.codePointAt(found - 1)! > 0xffff ? found - 1 : found;
}
