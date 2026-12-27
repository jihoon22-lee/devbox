// Draws the blocks of one chunk.
import type { SyntaxNode } from "@lezer/common";
import { type CSSProperties, createContext, Fragment, type ReactNode, useContext } from "react";
import { CodeBlock } from "./CodeBlock";
import { lineCount } from "./codeLines";
import { FOLD_OVER } from "./cut";
import { DEPTH, type Draw, inline } from "./inline";
import s from "./Markdown.module.css";
import { type Block, startOf } from "./read";
import { TableBlock } from "./TableBlock";

/** The text of this chunk still grows. Read only by code and tables, so that nothing else is drawn when it ends. */
export const GrowingContext = createContext(false);

export interface ChunkContext {
  /** "<position>:<part>" */
  keep: string;
  onPath: Draw["onPath"];
}

/** Adds what tells a block apart to the draw context of its nodes. */
type Place = Draw & { keep: string };

function Code(props: { info: string; code: string; keep: string; source?: Block }) {
  return <CodeBlock {...props} open={useContext(GrowingContext)} />;
}

function Table(props: { block: Block & { kind: "table" }; keep: string; onPath: Draw["onPath"] }) {
  return <TableBlock {...props} open={useContext(GrowingContext)} />;
}

/** The inline content of a block, without the blanks around it. */
function content(node: SyntaxNode, place: Place, depth: number): ReactNode {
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

/** An ordered list with room for its numbers: a chunk clips what stands left of it. */
function Ordered({ start, digits, children }: { start: number; digits: number; children: ReactNode }) {
  return (
    <ol start={start} style={{ "--digits": digits } as CSSProperties}>
      {children}
    </ol>
  );
}

const digitsOf = (number: number) => String(number).length;

const children = (node: SyntaxNode, place: Place, depth: number) => {
  const out: ReactNode[] = [];
  for (let child = node.firstChild; child; child = child.nextSibling)
    out.push(<Fragment key={child.from}>{element(child, place, depth + 1)}</Fragment>);
  return out;
};

/** The row and conversation already account for two heading levels. */
export function headingTag(name: string) {
  if (name === "ATXHeading1" || name === "SetextHeading1") return "h3";
  if (name === "ATXHeading2" || name === "SetextHeading2") return "h4";
  if (name === "ATXHeading3") return "h5";
  return "h6";
}

function element(node: SyntaxNode, place: Place, depth: number): ReactNode {
  const source = () => place.text.slice(node.from, node.to);
  if (depth > DEPTH) return <p className={s.literal}>{source()}</p>;
  switch (node.name) {
    case "ATXHeading1":
    case "SetextHeading1":
    case "ATXHeading2":
    case "SetextHeading2":
    case "ATXHeading3":
    case "ATXHeading4":
    case "ATXHeading5":
    case "ATXHeading6": {
      const Heading = headingTag(node.name);
      return <Heading>{content(node, place, depth)}</Heading>;
    }
    case "Paragraph":
      return <p>{content(node, place, depth)}</p>;
    case "BulletList":
      return <ul>{children(node, place, depth)}</ul>;
    case "OrderedList": {
      const start = startOf(node, place.text);
      const items = node.getChildren("ListItem").length;
      return (
        <Ordered start={start} digits={digitsOf(start + items - 1)}>
          {children(node, place, depth)}
        </Ordered>
      );
    }
    case "ListItem":
      return <li>{children(node, place, depth)}</li>;
    case "Blockquote":
      return <blockquote>{children(node, place, depth)}</blockquote>;
    case "HorizontalRule":
      return <hr />;
    case "Task": {
      const done = /x/i.test(place.text.slice(node.from, node.from + 3));
      return (
        <>
          <input type="checkbox" disabled checked={done} aria-label={done ? "끝남" : "안 끝남"} />{" "}
          {content(node, place, depth)}
        </>
      );
    }
    case "Table": {
      const key = `${place.keep}.${node.from}`;
      const block = { kind: "table" as const, key, text: place.text, node, refs: place.refs };
      return <Table block={block} keep={key} onPath={place.onPath} />;
    }
    case "FencedCode":
    case "CodeBlock": {
      const info = node.getChild("CodeInfo");
      const code = node
        .getChildren("CodeText")
        .map((part) => place.text.slice(part.from, part.to))
        .join("");
      return (
        <Code
          info={info ? place.text.slice(info.from, info.to) : ""}
          code={code.replace(/\n$/, "")}
          keep={`${place.keep}.${node.from}`}
        />
      );
    }
    case "LinkReference":
    case "QuoteMark":
    case "ListMark":
      return null;
    default:
      return <p className={s.literal}>{source()}</p>;
  }
}

/** The items of a list that is drawn in groups. */
function Items({ block, place }: { block: Block & { kind: "items" }; place: Place }) {
  const { list, items, start } = block;
  const drawn = items.map((item) => <Fragment key={item.from}>{element(item, place, 1)}</Fragment>);
  if (list.name === "BulletList") return <ul>{drawn}</ul>;
  return (
    // At least three digits, so that the groups of one list line up up to 999.
    <Ordered start={start} digits={Math.max(3, digitsOf(start + items.length - 1))}>
      {drawn}
    </Ordered>
  );
}

function drawBlock(block: Block, { keep, onPath }: ChunkContext): ReactNode {
  const own = `${keep}:${block.key}`;
  switch (block.kind) {
    case "code":
      return <Code info={block.info} code={block.code} keep={own} source={block} />;
    case "text":
      return <div className={s.text}>{block.text}</div>;
    case "table":
      return <Table block={block} keep={own} onPath={onPath} />;
    case "items":
      return <Items block={block} place={{ text: block.text, refs: block.refs, onPath, keep: own }} />;
    case "node":
      return element(block.node, { text: block.text, refs: block.refs, onPath, keep: own }, 0);
  }
}

export function drawChunk(chunk: readonly Block[], _index: number, context: ChunkContext): ReactNode {
  return chunk.map((block) => <Fragment key={block.key}>{drawBlock(block, context)}</Fragment>);
}

const heights = new WeakMap<readonly Block[], number>();

/** A guess of the height of a chunk that has not been on screen yet. */
export function guessedHeight(chunk: readonly Block[]): number {
  const prior = heights.get(chunk);
  if (prior !== undefined) return prior;
  let height = 0;
  for (const block of chunk) {
    if (block.kind === "code") height += lineCount(block.code, FOLD_OVER) * 17 + 40;
    else if (block.kind === "text") height += Math.ceil(block.text.length / 80) * 21;
    else if (block.kind === "items") height += lineCount(block.text) * 21 + block.items.length * 4;
    else if (block.kind === "table") height += lineCount(block.text) * 29;
    else height += lineCount(block.text) * 21 + 8;
  }
  heights.set(chunk, height);
  return height;
}
