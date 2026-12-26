import type { SyntaxNode } from "@lezer/common";
import { memo, useMemo } from "react";
import { MoreButton } from "../CardButton";
import { cutText } from "../chatText";
import { useOpened } from "../opened";
import { type Draw, inline } from "./inline";
import s from "./Markdown.module.css";
import { parser } from "./parser";
import type { Block } from "./read";

/** Rows of one `tbody`, and of one parse of the rows that were not drawn at first. */
const GROUP = 40;
const STEP = 2000;
/** More than this is not drawn as a table: every short row is filled up to the width of the head. */
const COLUMNS = 200;
const CELLS = 20_000;

type Align = "left" | "center" | "right" | undefined;

/** The cells by their column: an empty one has no node, so the delimiters are counted. */
function cellsOf(row: SyntaxNode): (SyntaxNode | undefined)[] {
  const cells: (SyntaxNode | undefined)[] = [];
  let column = 0;
  for (let child = row.firstChild; child; child = child.nextSibling) {
    if (child.name === "TableCell") cells[column] = child;
    else if (child.name === "TableDelimiter" && child.from !== row.from) column++;
  }
  return cells;
}

function alignments(delimiter: string): Align[] {
  return delimiter
    .trim()
    .replace(/^\||\|$/g, "")
    .split("|")
    .map((cell) => {
      const [left, right] = [cell.trim().startsWith(":"), cell.trim().endsWith(":")];
      return right ? (left ? "center" : "right") : left ? "left" : undefined;
    });
}

function Rows({ rows, aligns, draw }: { rows: SyntaxNode[]; aligns: Align[]; draw: Draw }) {
  return (
    <tbody>
      {rows.map((row) => {
        const cells = cellsOf(row);
        return (
          <tr key={row.from}>
            {aligns.map((align, column) => {
              const cell = cells[column];
              return (
                <td key={column} style={{ textAlign: align }}>
                  {cell && inline(cell, draw, 0)}
                </td>
              );
            })}
          </tr>
        );
      })}
    </tbody>
  );
}

/** Rows that were left out: parsed behind the two lines of the head, which are not drawn again. */
const More = memo(function More({
  source,
  aligns,
  refs,
  onPath,
}: {
  source: string;
  aligns: Align[];
  refs: Draw["refs"];
  onPath: Draw["onPath"];
}) {
  const table = parser.parse(source).topNode.firstChild;
  const rows = table?.getChildren("TableRow") ?? [];
  // A line may end the table for the grammar: what follows it is shown as it is, in its place.
  const after = source.slice(table?.to ?? 0).replace(/^\n/, "");
  return (
    <>
      <Rows rows={rows} aligns={aligns} draw={{ text: source, refs, onPath, table: true }} />
      {after && (
        <tbody>
          <tr>
            <td colSpan={aligns.length}>
              <div className={s.text}>{after}</div>
            </td>
          </tr>
        </tbody>
      )}
    </>
  );
});

/** Appended rows change the caption while the parsed head and the visible rows stay the same. */
const FirstRows = memo(function FirstRows({
  node,
  rows,
  aligns,
  text,
  refs,
  onPath,
}: Pick<Draw, "text" | "refs" | "onPath"> & { node: SyntaxNode; rows: SyntaxNode[]; aligns: Align[] }) {
  const draw: Draw = { text, refs, onPath, table: true };
  const head = node.getChild("TableHeader");
  const headCells = head ? cellsOf(head) : [];
  const groups: SyntaxNode[][] = [];
  for (let at = 0; at < rows.length; at += GROUP) groups.push(rows.slice(at, at + GROUP));
  return (
    <>
      {" "}
      <thead>
        <tr>
          {aligns.map((align, column) => {
            const cell = headCells[column];
            return (
              <th key={column} scope="col" style={{ textAlign: align }}>
                {cell && inline(cell, draw, 0)}
              </th>
            );
          })}
        </tr>
      </thead>
      {groups.map((group, index) => (
        <Rows key={index} rows={group} aligns={aligns} draw={draw} />
      ))}
    </>
  );
});

export function TableBlock({
  block,
  open,
  keep,
  onPath,
}: {
  block: Block & { kind: "table" };
  /** The answer still grows. */
  open: boolean;
  keep: string;
  onPath: Draw["onPath"];
}) {
  const { node, text, refs, rest } = block;
  const delimiter = node.getChild("TableDelimiter");
  const headText = text.slice(node.from, delimiter?.to ?? node.from);
  const delimiterText = delimiter ? text.slice(delimiter.from, delimiter.to) : "";
  const aligns = useMemo(() => alignments(delimiterText), [delimiterText]);
  const rows = useMemo(() => node.getChildren("TableRow"), [node]);
  const [pressed, setShown] = useOpened(keep, 0);
  const lines = useMemo(
    () => (pressed ? (rest?.text.replace(/\n$/, "").split("\n") ?? []) : []),
    [pressed, rest?.text],
  );
  const shown = Math.min(pressed, lines.length);
  const remaining = (rest?.count ?? 0) - shown;
  // How many rows may be drawn as cells, the head counted off.
  const room = aligns.length > COLUMNS ? 0 : Math.floor(CELLS / Math.max(1, aligns.length)) - 1;
  if (rows.length > room)
    return <div className={s.text}>{text.slice(node.from, node.to) + (rest ? `\n${rest.text}` : "")}</div>;
  const drawn = Math.min(shown, room - rows.length);
  const asText = lines.slice(drawn, shown).join("\n");
  const more: string[] = [];
  for (let at = 0; at < drawn; at += GROUP)
    more.push(`${headText}\n${lines.slice(at, Math.min(drawn, at + GROUP)).join("\n")}`);
  return (
    <div className={s.block}>
      <div className={s.scroll}>
        <table className={s.table}>
          <FirstRows node={node} rows={rows} aligns={aligns} text={text} refs={refs} onPath={onPath} />
          {more.map((source, index) => (
            <More key={`more${index}`} source={source} aligns={aligns} refs={refs} onPath={onPath} />
          ))}
        </table>
      </div>
      {asText && <div className={s.text}>{asText}</div>}
      {remaining > 0 && (
        <div className={s.head}>
          <span data-selectable>{cutText("처음", rows.length + shown, remaining)}</span>
          {open ? (
            <span>전체는 답변이 끝난 뒤에 볼 수 있습니다</span>
          ) : (
            <MoreButton onClick={() => setShown(shown + Math.min(remaining, STEP))}>
              {remaining > STEP ? "2,000줄 더 보기" : "모두 보기"}
            </MoreButton>
          )}
        </div>
      )}
    </div>
  );
}
