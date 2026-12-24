// Draws the inside of a paragraph, a heading or a cell. The text comes from a tool: elements are made, never HTML.
import type { SyntaxNode } from "@lezer/common";
import { decodeHTMLStrict } from "entities";
import { Fragment, type ReactNode } from "react";
import { openExternal } from "../../../../shell/external";
import { paths, target } from "./links";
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
}

/** Deeper than this everything is shown as characters. */
export const DEPTH = 64;

/** Characters that turn the direction of the text around, which could hide where a link goes. */
const BIDI = /[\u202a-\u202e\u2066-\u2069]/g;

const shown = (text: string, draw: Draw) => (draw.inLink ? text.replace(BIDI, "") : text);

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
      <button key={index} type="button" className={s.path} onClick={() => onPath(part.path, part.line)}>
        {part.text}
      </button>
    ),
  );
}

/** What leads to `url`, showing `label`. `itself`: the label is the address. */
function reference(url: string, label: ReactNode, itself: boolean, draw: Draw): ReactNode {
  const to = target(url);
  if (to.kind === "web") {
    const open = () => void openExternal(to.href);
    return (
      // No href: a window that went to it would leave the app.
      <a
        role="link"
        tabIndex={0}
        className={s.link}
        title={to.href}
        onClick={open}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.repeat) open();
        }}
      >
        <bdi>{label}</bdi>
        {!itself && (
          <span className={s.host}>
            {" "}
            (<bdi>{to.host}</bdi>)
          </span>
        )}
      </a>
    );
  }
  const { onPath } = draw;
  if (to.kind === "path" && onPath)
    return (
      <button type="button" className={s.path} title={url} onClick={() => onPath(to.path, to.line)}>
        <bdi>{label}</bdi>
      </button>
    );
  return (
    <span title={url}>
      <bdi>{label}</bdi>
    </span>
  );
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
    const label = `이미지: ${inner.replace(BIDI, "")}`;
    return draw.inLink ? label : reference(to, label, false, draw);
  }
  const label = inline(node, { ...draw, inLink: true }, depth, open.to, close.from);
  return reference(to, label, inner === to && inner.search(BIDI) < 0, draw);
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
      return <br />;
    case "Escape":
      return shown(draw.text.slice(node.from + 1, node.to), draw);
    case "Entity":
      return shown(decodeHTMLStrict(source()), draw);
    case "InlineCode": {
      const marks = node.getChildren("CodeMark");
      let code = draw.text.slice(marks[0]?.to ?? node.from, marks.at(-1)?.from ?? node.to).replace(/\r?\n/g, " ");
      if (draw.table) code = code.replace(/\\\|/g, "|");
      return <code className={s.code}>{shown(code, draw)}</code>;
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
      return reference(found, found.replace(BIDI, ""), found.search(BIDI) < 0, draw);
    }
    case "LinkTitle":
    case "TaskMarker":
      return null;
    default:
      // The marks are not drawn. HTML and whatever else is unknown are the characters.
      return node.name.endsWith("Mark") ? null : shown(source(), draw);
  }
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
    if (end > at) out.push(<Fragment key={`t${at}`}>{words(draw.text.slice(at, end), draw)}</Fragment>);
  };
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (child.from < from || child.to > to) continue;
    text(child.from);
    out.push(<Fragment key={child.from}>{element(child, draw, depth + 1, typed)}</Fragment>);
    at = child.to;
  }
  text(to);
  return out;
}
