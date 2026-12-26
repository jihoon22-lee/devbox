/** The blocks that can be put into a note, in the order of the list behind `/` and [+]. */
import type { Shape } from "./shape";

export interface BlockEntry {
  id:
    | "text"
    | "h1"
    | "h2"
    | "h3"
    | "h4"
    | "h5"
    | "h6"
    | "bullet"
    | "number"
    | "task"
    | "quote"
    | "callout"
    | "fold"
    | "table"
    | "code"
    | "diagram"
    | "database"
    | "rule";
  name: string;
  /** Other words it is found by. */
  words: readonly string[];
  lines: readonly string[];
  /** Where the cursor goes. */
  at: readonly [line: number, column: number];
  /** Another empty place of the block that is typed into next. */
  also?: readonly [line: number, column: number];
  /** What the parser has to make of the lines; `*` is anything. Null for text, of which there is none yet. */
  sees: Shape | null;
}

const heading = (level: 1 | 2 | 3 | 4 | 5 | 6): BlockEntry => ({
  id: `h${level}`,
  name: `제목 ${level}단계`,
  words: ["heading", `h${level}`],
  lines: [`${"#".repeat(level)} `],
  at: [0, level + 1],
  sees: [`ATXHeading${level}`, "*"],
});
const QUOTE: Shape = ["Blockquote", "*"];
const FENCE: Shape = ["FencedCode", "*"];

export const blockEntries: readonly BlockEntry[] = [
  { id: "text", name: "본문", words: ["text", "paragraph"], lines: [""], at: [0, 0], sees: null },
  heading(1),
  heading(2),
  heading(3),
  {
    id: "bullet",
    name: "글머리표",
    words: ["목록", "bullet", "list"],
    lines: ["- "],
    at: [0, 2],
    sees: ["BulletList", ["ListItem"]],
  },
  {
    id: "number",
    name: "순서 있는 목록",
    words: ["번호", "number", "ordered", "list"],
    lines: ["1. "],
    at: [0, 3],
    sees: ["OrderedList", ["ListItem"]],
  },
  {
    id: "task",
    name: "할 일",
    words: ["체크", "todo", "task", "check"],
    lines: ["- [ ] "],
    at: [0, 6],
    sees: ["BulletList", ["ListItem", ["Task", "*"]]],
  },
  { id: "quote", name: "인용", words: ["quote"], lines: ["> "], at: [0, 2], sees: QUOTE },
  {
    id: "callout",
    name: "안내",
    words: ["callout", "note"],
    lines: ["> [!NOTE]", "> "],
    at: [1, 2],
    sees: QUOTE,
  },
  {
    id: "fold",
    name: "접는 안내",
    words: ["접기", "토글", "toggle", "fold"],
    lines: ["> [!NOTE]- ", "> "],
    at: [0, 11],
    also: [1, 2],
    sees: QUOTE,
  },
  {
    id: "table",
    name: "표",
    words: ["테이블", "table"],
    lines: ["|  |  |", "|---|---|", "|  |  |"],
    at: [0, 2],
    sees: ["Table", "*"],
  },
  {
    id: "database",
    name: "데이터베이스",
    words: ["database", "db", "표", "보드"],
    lines: ["```devbox-db", "{}", "```"],
    at: [1, 0],
    sees: FENCE,
  },
  { id: "code", name: "코드", words: ["code"], lines: ["```", "", "```"], at: [1, 0], sees: FENCE },
  {
    id: "diagram",
    name: "다이어그램",
    words: ["mermaid", "diagram"],
    lines: ["```mermaid", "", "```"],
    at: [1, 0],
    sees: FENCE,
  },
  {
    id: "rule",
    name: "구분선",
    words: ["줄", "rule", "divider", "hr"],
    lines: ["---", ""],
    at: [1, 0],
    sees: ["HorizontalRule", "*"],
  },
  heading(4),
  heading(5),
  heading(6),
];
