import { describe, expect, it } from "vitest";
import { type Cut, cut, type Piece, source } from "./cut";
import { parser } from "./parser";
import { document, random } from "./random";

type Top = [name: string, from: number, to: number];

function blocks(text: string, offset = 0): Top[] {
  const found: Top[] = [];
  for (let node = parser.parse(text).topNode.firstChild; node; node = node.nextSibling) {
    found.push([node.name, offset + node.from, offset + node.to]);
  }
  return found;
}

/** The top blocks of the pieces parsed one by one. Rows lengthen the table before them. */
function fromPieces(text: string, pieces: readonly Piece[]): Top[] {
  const found: Top[] = [];
  for (const piece of pieces) {
    if (piece.kind !== "rows") found.push(...blocks(source(text, piece), piece.from));
    else {
      const table = found.at(-1) as Top;
      expect(table[0]).toBe("Table");
      table[2] = piece.to - (text[piece.to - 1] === "\n" ? 1 : 0);
    }
  }
  return found;
}

const joined = (text: string, pieces: readonly Piece[]) =>
  pieces.map((piece) => text.slice(piece.from, piece.to)).join("");
const kinds = (text: string) => cut(text).pieces.map((piece) => piece.kind);
const rows = (count: number, row = "| 1 | 2 |") => `| a | b |\n|---|---|\n${`${row}\n`.repeat(count)}`;

const next = random(20261224);
const documents = Array.from({ length: 2000 }, () => document(next));

const cases = [
  "~~~\n```\n~~~\n뒤",
  "````\n```\n````\n뒤",
  "```ts\nconst a = 1;\n```\n뒤",
  "```\n끝나지 않음\n",
  "``` `x`\n글",
  "  ```\n```\n뒤 글\n",
  "  ```\ncode\n  ```\n| a |\n|-|\n",
  "- a\n\n  ```\ncode\n```\n```\nx\n```\n",
  "- ```\n  a\n  ```\n```\nb\n```\n",
  "> ```\n> a\n```\nb\n```\n",
  "글\n```\n코드\n```",
  "- a\n```\n코드\n```\n",
  `${rows(201)}\n글`,
  `글\n${rows(230)}- 목록`,
  `a | b\n| h |\n|---|\n${"| 1 |\n".repeat(230)}\n`,
  `\`\`\`\n${rows(230)}\`\`\`\n`,
  `  \`\`\`\n${rows(230)}\`\`\`\n\n글`,
];

// Documents the random ones failed on, each shrunk to the lines that made it fail.
const found = [
  "- ```\n~~~",
  "- 항목\n- \n\n   ```\n```ts",
  "- 항목\n---\n   ```\n```",
  "1. 하나\n-\n   ```\n```",
  "- 항목\n| 1 | 2 |\n|---|---|\n   ```\n```ts",
  "1.\n\n    ~~~\n  이어지는 줄\n    ~~~\n```",
  "- \n     ```\n\n    ~~~\n```ts",
  "-\n  - 안쪽\n\n   ~~~\n```",
  "> - 인용\n- \n   ```sh\n````\n~~~",
  "> - 인용\n> > 깊은 인용\n- \n   ~~~\n````",
  "[ref]: /u\n    ```\n===\n2. 둘\n   ~~~\n```",
  "-     다섯\n=\n  ```\n```",
  "> ---\n2. 둘\n   ~~~\n~~~\n```ts",
  "- | -\n  > 들여 인용\n> \n  ```sh\n```",
  "- # 안 제목\n      여섯 칸\n| - |\n  ```\n````",
];

describe("cut", () => {
  it.each([...cases, ...found])("joins to the whole text and keeps the blocks: %j", (text) => {
    const { pieces } = cut(text);
    expect(joined(text, pieces)).toBe(text);
    expect(fromPieces(text, pieces)).toEqual(blocks(text));
  });

  it("joins random documents and keeps their blocks", () => {
    const seen = new Set<string>();
    for (const text of documents) {
      const { pieces } = cut(text);
      expect(joined(text, pieces)).toBe(text);
      expect({ text, blocks: fromPieces(text, pieces) }).toEqual({ text, blocks: blocks(text) });
      for (const piece of pieces) seen.add(piece.kind);
    }
    expect([...seen].sort()).toEqual(["code", "markdown", "rows"]);
  });

  it("does not close a tilde fence with backticks", () => {
    const text = "~~~js\n```\na\n~~~\n뒤";
    const [code, after] = cut(text).pieces;
    expect(code).toMatchObject({ kind: "code", info: "js", closed: true });
    expect(code?.kind === "code" && text.slice(code.body, code.bodyEnd)).toBe("```\na");
    expect(after?.kind).toBe("markdown");
  });

  it("marks a fence without an end as open", () => {
    const text = "```\na\n";
    const [code] = cut(text).pieces;
    expect(code).toMatchObject({ kind: "code", info: "", closed: false });
    expect(code?.kind === "code" && text.slice(code.body, code.bodyEnd)).toBe("a");
  });

  it("leaves an indented fence to the grammar", () => {
    expect(kinds("  ```\n  a\n  ```\n")).toEqual(["markdown"]);
  });

  it("splits a table after its 200th row", () => {
    expect(kinds(rows(200))).toEqual(["markdown"]);
    expect(cut(rows(201)).pieces[1]).toMatchObject({ kind: "rows", count: 1 });
    expect(kinds(`${rows(201)}\n뒤 문단`)).toEqual(["markdown", "rows", "markdown"]);
  });

  it("ends the rows of a table that starts with a pipe at a line without one", () => {
    expect(kinds(`${rows(202)}뒤 문단`)).toEqual(["markdown", "rows", "markdown"]);
  });

  it("counts the length and the marks of one paragraph", () => {
    expect(kinds(`${"가".repeat(32_768)}\n`)).toEqual(["markdown"]);
    expect(kinds(`${"가".repeat(32_769)}\n`)).toEqual(["plain"]);
    expect(kinds("*a".repeat(2000))).toEqual(["markdown"]);
    expect(kinds("*a".repeat(2001))).toEqual(["plain"]);
    expect(kinds(`${"가".repeat(20_000)}\n${"나".repeat(20_000)}`)).toEqual(["plain"]);
    expect(kinds(`> ${"가".repeat(200)}\n`.repeat(200))).toEqual(["plain"]);
    expect(kinds(`- ${"가".repeat(200)}\n`.repeat(200))).toEqual(["markdown"]);
  });

  it.each([">", "- ", "![", "[a]("])("keeps 20,000 of %j as plain text and reads on", (mark) => {
    const pieces = cut(`${mark.repeat(20_000)}\n\n뒤 문단`).pieces;
    expect(pieces.map((piece) => piece.kind)).toEqual(["plain", "markdown"]);
    expect(pieces[0]?.to).toBe(mark.length * 20_000 + 1);
  });

  it("counts marks row by row in a table", () => {
    expect(kinds(rows(200, "| **이름_하나** | **이름_하나** |"))).toEqual(["markdown"]);
  });
});

describe("cut of a growing text", () => {
  const grows = (text: string, step: () => number) => {
    let before: Cut | undefined;
    for (let end = 0; end < text.length; ) {
      end = Math.min(text.length, end + step());
      const now = cut(text.slice(0, end), before);
      expect(now).toEqual(cut(text.slice(0, end)));
      // A piece that keeps its place and is not the last is the object it was.
      now.pieces.slice(0, -1).forEach((piece, index) => {
        const old = before?.pieces[index];
        if (old && old.kind === piece.kind && old.from === piece.from && old.to === piece.to) expect(piece).toBe(old);
      });
      before = now;
    }
  };

  it("a_growing_text_is_cut_the_same", () => {
    const step = random(7);
    for (const text of [...cases, ...found]) grows(text, () => 1 + Math.floor(step() * 40));
    for (const text of documents.slice(0, 100)) grows(text, () => 1);
    for (const text of documents.slice(100)) grows(text, () => 1 + Math.floor(step() * 30));
  });

  it("goes on where it stopped with plain text", () => {
    grows(`앞\n\n${"[a](".repeat(3000)}\n\n뒤\n`, () => 997);
  });

  it("starts over for another text", () => {
    const before = cut("```\na\n```\n");
    expect(cut("글", before)).toEqual(cut("글"));
  });
});
