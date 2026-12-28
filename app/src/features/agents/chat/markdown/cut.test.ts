import { describe, expect, it, vi } from "vitest";
import { type Cut, cut, type Piece, source } from "./cut";
import { parser } from "./parser";
import { read } from "./read";
import { document, random } from "./test-random";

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
  "- > 안 인용\n  ===\n:-:|\n   ~~~\n~~~\n```ts",
  ">  - a\n> ===\n1.\n   ~~~\n```",
  "- 항목\n  - \n      여섯 칸\n| a | b |\n   ~~~\n~~~\n\n###### 여섯",
  "+ 더하기\n  > 들여 인용\n> ===\n  ```\n```",
  "-     다섯\n  > 들여 인용\n> ===\n  ```\n````",
  "- \n  1.\n      여섯 칸\n  |-|\n\n  ```sh\n\n|",
  "- 항목\n  - \n      여섯 칸\n| a | b |\n   ~~~\n~~~\n\n###### 여섯",
  "+ 더하기\n  > 들여 인용\n> ===\n  ```\n\n[ref]: https://example.com",
  "- \n  1.\n      여섯 칸\n\n  ```sh\n\n|",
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

  it("cuts a long markdown piece before a new block after a blank line", () => {
    expect(kinds("하나\n\n둘\n\n셋")).toEqual(["markdown"]);
    const { pieces } = cut("하나 문단\n\n# 둘\n\n> 셋\n\n넷", undefined, 4);
    expect(pieces.map((piece) => piece.from)).toEqual([0, 7, 12, 17]);
    expect(cut("가".repeat(20_000).concat("\n\n").repeat(3)).pieces).toHaveLength(2);
  });

  it.each([
    "- 하나\n\n- 둘",
    "- 하나\n\n  이어짐",
    "-\n\n- 둘",
    "  ```\n\n뒤",
    "<!--\n\n뒤\n-->",
    "<pre>\n\n뒤\n</pre>",
    "- <!--\n\n  뒤",
    "    코드\n\n    코드",
    "하나\n둘",
  ])("does not cut inside what is open: %j", (text) => {
    expect(cut(text, undefined, 0).pieces).toHaveLength(1);
  });

  it.each([0, 40])("keeps the blocks when long pieces are cut every %i characters", (long) => {
    let cuts = 0;
    const gap = random(3);
    // More blank lines than the documents have, so that there are places to cut at.
    const spaced = documents.map((text) => text.replace(/\n/g, () => (gap() < 0.3 ? "\n\n" : "\n")));
    for (const text of [...cases, ...found, ...documents, ...spaced]) {
      const { pieces } = cut(text, undefined, long);
      expect(joined(text, pieces)).toBe(text);
      expect({ text, blocks: fromPieces(text, pieces) }).toEqual({ text, blocks: blocks(text) });
      cuts += pieces.length - cut(text).pieces.length;
    }
    expect(cuts).toBeGreaterThan(1000);
  });

  it("keeps an address the grammar would recount too often as plain text", () => {
    expect(kinds(`http://a.bc/${")".repeat(200)}`)).toEqual(["markdown"]);
    expect(kinds(`http://a.bc/${")".repeat(201)}\n\n뒤`)).toEqual(["plain", "markdown"]);
    expect(kinds(`http://a.bc/${").".repeat(201)}`)).toEqual(["plain"]);
    expect(kinds(`보기 www.a.bc/${"&a;".repeat(201)}`)).toEqual(["plain"]);
    // Only one address counts: not marks outside it, not two addresses together.
    expect(kinds(")".repeat(300))).toEqual(["markdown"]);
    expect(kinds(`http://a.bc/ ${") ".repeat(300)}`)).toEqual(["markdown"]);
    expect(kinds(`http://a.bc/${")".repeat(150)} http://a.bc/${";".repeat(150)}`)).toEqual(["markdown"]);
    const parse = vi.spyOn(parser, "startParse");
    read(`http://a.bc/${").".repeat(16_000)}`, false);
    expect(parse.mock.calls.reduce((sum, [input]) => sum + input.length, 0)).toBe(0);
    parse.mockRestore();
  });

  it.each(["- a\n  - b\n    - c\n      ", "1. a\n   1. b\n      1. c\n         "])(
    "sees the end of a fence three items deep: %j",
    (head) => {
      const indent = " ".repeat(head.length - head.lastIndexOf("\n") - 1);
      const text = `${head}\`\`\`\n${indent}x\n${indent}\`\`\`\n\n뒤\n\n끝`;
      expect(cut(text, undefined, 0).pieces.length).toBeGreaterThan(1);
      expect(fromPieces(text, cut(text, undefined, 0).pieces)).toEqual(blocks(text));
    },
  );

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
  const grows = (text: string, step: () => number, long?: number) => {
    let before: Cut | undefined;
    for (let end = 0; end < text.length; ) {
      end = Math.min(text.length, end + step());
      const now = cut(text.slice(0, end), before, long);
      expect(now).toEqual(cut(text.slice(0, end), undefined, long));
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

  it("cuts long pieces of a growing text the same", () => {
    const step = random(9);
    for (const text of [...cases, ...found, ...documents.slice(0, 500)])
      grows(text, () => 1 + Math.floor(step() * 30), 20);
  });

  it("a_piece_compares_only_the_end", () => {
    let text = Array.from({ length: 500 }, (_, i) => `문단\n\n\`\`\`\nx = ${i};\n\`\`\`\n\n`).join("");
    let now = cut(text);
    // The first piece of text may still go through all of them once.
    now = cut((text += "다음 "), now);
    // Two pieces that are not the same object are compared by their fields.
    const compared = vi.spyOn(Object, "entries");
    now = cut((text += "글"), now);
    expect(now.pieces.length).toBeGreaterThan(1000);
    expect(compared.mock.calls.length).toBeLessThan(5);
    compared.mockRestore();
  });

  it("skips inline scans when a long open line is already plain by length", () => {
    const head = "word ".repeat(6600);
    const before = cut(head);
    const text = `${head}한 글자 더`;
    const chars = vi.spyOn(String.prototype, "charCodeAt");
    const addresses = vi.spyOn(String.prototype, "matchAll");
    let now: Cut;
    try {
      now = cut(text, before);
      const searches = addresses.mock.calls.length;
      expect(chars.mock.calls.length).toBeLessThan(4096);
      expect(searches).toBe(0);
    } finally {
      addresses.mockRestore();
      chars.mockRestore();
    }
    expect(now.pieces).toEqual([{ kind: "plain", from: 0, to: text.length }]);
    const closed = `${text}\n\n**뒤**`;
    expect(cut(closed, now).pieces).toEqual([
      { kind: "plain", from: 0, to: text.length + 1 },
      { kind: "markdown", from: text.length + 1, to: closed.length },
    ]);
  });

  it("goes on where it stopped with plain text", () => {
    grows(`앞\n\n${"[a](".repeat(3000)}\n\n뒤\n`, () => 997);
  });

  it("starts over for another text", () => {
    const before = cut("```\na\n```\n");
    expect(cut("글", before)).toEqual(cut("글"));
  });
});
