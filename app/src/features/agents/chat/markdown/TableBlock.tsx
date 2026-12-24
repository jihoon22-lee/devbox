import type { SyntaxNode } from "@lezer/common";
import { memo, useMemo } from "react";
import { Button } from "../../../../ui";
import { useOpened } from "../opened";
import { type Draw, inline } from "./inline";
import s from "./Markdown.module.css";
import { parser } from "./parser";
import type { Block } from "./read";

/** Rows of one `tbody`, and of one parse of the rows that were not drawn at first. */
const GROUP = 40;
const STEP = 2000;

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
  const rows = parser.parse(source).topNode.firstChild?.getChildren("TableRow") ?? [];
  return <Rows rows={rows} aligns={aligns} draw={{ text: source, refs, onPath, table: true }} />;
});

const count = (value: number) => value.toLocaleString("ko-KR");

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
  const head = node.getChild("TableHeader");
  const headText = text.slice(node.from, delimiter?.to ?? node.from);
  const delimiterText = delimiter ? text.slice(delimiter.from, delimiter.to) : "";
  const aligns = useMemo(() => alignments(delimiterText), [delimiterText]);
  const draw: Draw = { text, refs, onPath, table: true };
  const rows = node.getChildren("TableRow");
  const lines = useMemo(() => rest?.text.replace(/\n$/, "").split("\n") ?? [], [rest?.text]);
  const [pressed, setShown] = useOpened(keep, 0);
  const shown = Math.min(pressed, lines.length);
  const remaining = (rest?.count ?? 0) - shown;
  const headCells = head ? cellsOf(head) : [];
  const groups: SyntaxNode[][] = [];
  for (let at = 0; at < rows.length; at += GROUP) groups.push(rows.slice(at, at + GROUP));
  const more: string[] = [];
  for (let at = 0; at < shown; at += GROUP)
    more.push(`${headText}\n${lines.slice(at, Math.min(shown, at + GROUP)).join("\n")}`);
  return (
    <div className={s.block}>
      <div className={s.scroll}>
        <table className={s.table}>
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
          {more.map((source, index) => (
            <More key={`more${index}`} source={source} aligns={aligns} refs={refs} onPath={onPath} />
          ))}
        </table>
      </div>
      {remaining > 0 && (
        <div className={s.head}>
          <span>
            처음 {count(rows.length + shown)}줄만 보입니다 · 나머지 {count(remaining)}줄
          </span>
          {open ? (
            <span>전체는 답변이 끝난 뒤에 볼 수 있습니다</span>
          ) : (
            <Button size="sm" data-more onClick={() => setShown(shown + Math.min(remaining, STEP))}>
              {remaining > STEP ? "2,000줄 더 보기" : "모두 보기"}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}
