import { describe, expect, it } from "vitest";
import { document, random } from "./random";
import { type Block, type Reading, read, readSlowly } from "./read";

/** Where a block stands and what is in it, without the objects it is made of. */
function shape(block: Block) {
  switch (block.kind) {
    case "node":
      return [block.kind, block.key, block.node.from, block.node.to, block.node.toTree().toString()];
    case "items":
      return [
        block.kind,
        block.key,
        block.first,
        block.items.map((item) => [item.from, item.to, item.toTree().toString()]),
      ];
    case "table":
      return [block.kind, block.key, block.node.from, block.node.to, block.node.toTree().toString(), block.rest];
    default:
      return block;
  }
}
const shapes = (reading: Reading) => reading.blocks.map(shape);

/** Reads `after` on top of `before` and returns the blocks that were not there, after checking a fresh read. */
function grow(before: Reading, after: string, open = false) {
  const now = read(after, open, before);
  expect(shapes(now)).toEqual(shapes(read(after, open)));
  const old = new Set(before.blocks);
  return { now, made: now.blocks.filter((block) => !old.has(block)) };
}

const list = (count: number) => Array.from({ length: count }, (_, i) => `- 항목 ${i}`).join("\n");

describe("read", () => {
  it("makes a block of each kind", () => {
    const table = `| a | b |\n|---|---|\n${"| 1 | 2 |\n".repeat(201)}`;
    const reading = read(
      `# 제목\n\n문단\n\n${list(41)}\n\n\`\`\`ts\nx\n\`\`\`\n${table}\n${"가".repeat(40_000)}`,
      false,
    );
    expect(reading.blocks.map((block) => block.kind)).toEqual([
      "node",
      "node",
      "items",
      "items",
      "code",
      "table",
      "text",
      "text",
      "text",
    ]);
    const [, , first, second, code, rows, plain] = reading.blocks;
    expect(first).toMatchObject({ first: true });
    expect(second).toMatchObject({ first: false });
    expect(second?.kind === "items" && second.items.length).toBe(1);
    expect(code).toMatchObject({ info: "ts", code: "x", closed: true });
    expect(rows).toMatchObject({ rest: { text: "| 1 | 2 |\n", count: 1 } });
    expect(plain?.kind === "text" && plain.text.length).toBe(16 * 1024);
    expect(reading.chunks.map((chunk) => chunk.length)).toEqual([2, 1, 1, 1, 1, 1, 1, 1]);
    expect(new Set(reading.blocks.map((block) => block.key)).size).toBe(reading.blocks.length);
  });

  it("leaves a fence that is being closed out of the code", () => {
    expect(read("```\na\n``", true).blocks[0]).toMatchObject({ code: "a", closed: false });
    expect(read("````\n```\n", true).blocks[0]).toMatchObject({ code: "```" });
    expect(read("```\na\n``", false).blocks[0]).toMatchObject({ code: "a\n``" });
  });

  it("holds back the end of an open answer only", () => {
    const open = read("글\n\n**굵", true);
    expect(shape(open.blocks[1] as Block)).toContain("Paragraph(StrongEmphasis(EmphasisMark,EmphasisMark))");
    const { now } = grow(open, "글\n\n**굵");
    expect(shape(now.blocks[1] as Block)).toContain("Paragraph");
    expect(now.blocks[0]).toBe(open.blocks[0]);
  });

  it("only_the_end_changes", () => {
    const text = Array.from({ length: 5000 }, (_, i) => `문단 ${i}`).join("\n\n");
    const before = read(text, true);
    expect(before.blocks).toHaveLength(5000);
    const { now, made } = grow(before, `${text}\n한 줄`, true);
    expect(made.length).toBeLessThanOrEqual(2);
    expect(now.blocks).toHaveLength(5000);
    expect(now.chunks.filter((chunk, i) => chunk !== before.chunks[i])).toHaveLength(1);
  });

  it("a_long_list_changes_at_its_end", () => {
    const before = read(list(10_000), true);
    const { now, made } = grow(before, `${list(10_000)}\n- 끝`, true);
    expect(made).toHaveLength(1);
    expect(now.chunks.filter((chunk, i) => chunk !== before.chunks[i])).toHaveLength(1);
    expect(grow(now, `${list(10_000)}\n- 끝에 더`, true).made).toHaveLength(1);
  });

  it("a_saved_row_does_not_start_over", () => {
    const text = `# 제목\n\n${list(100)}\n\n\`\`\`\n코드\n\`\`\`\n| a |\n|---|\n${"| 1 |\n".repeat(250)}\n${"*a".repeat(3000)}`;
    const before = read(text, true);
    const now = read(`${text} `.slice(0, -1), true, before);
    expect(now.blocks).toHaveLength(before.blocks.length);
    now.blocks.forEach((block, i) => expect(block).toBe(before.blocks[i]));
    now.chunks.forEach((chunk, i) => expect(chunk).toBe(before.chunks[i]));
  });

  it("another_text_starts_over", () => {
    const before = read("첫 문단\n\n둘째", false);
    const { made, now } = grow(before, "첫 문단\n\n다른 글");
    expect(made).toEqual(now.blocks);
  });

  it("a_late_definition_changes_only_what_names_it", () => {
    const text = "[글][Ref  이름] 문단\n\n다른 [없음] 문단\n\n- [ref 이름]\n\n```\nx\n```\n끝\n";
    const before = read(text, false);
    const { now } = grow(before, `${text}\n[REF 이름]: https://one.example\n`);
    expect(now.blocks.map((block, i) => block === before.blocks[i])).toEqual([false, true, false, true, true, false]);
    const [named] = now.blocks;
    expect(named?.kind === "node" && named.refs.get("ref 이름")).toBe("https://one.example");
    // The first definition of a name stays.
    const later = grow(now, `${text}\n[REF 이름]: https://one.example\n[ref 이름]: <https://two.example>\n`);
    expect(later.now.blocks[0]).toBe(named);
  });

  it("grows the same as a fresh read", () => {
    const next = random(11);
    const long = [
      "[글][ref] 와 [x]\n\n",
      `${list(90)}\n`,
      `| a |\n|---|\n${"| 1 |\n".repeat(230)}`,
      "[ref]: /u\n",
      "```\n코드\n```\n",
    ];
    for (let doc = 0; doc < 250; doc++) {
      const text =
        doc % 10 ? document(next) : long.map(() => long[Math.floor(next() * long.length)]).join("\n") + document(next);
      let before: Reading | undefined;
      for (let end = 0; end < text.length; ) {
        end = Math.min(text.length, end + 1 + Math.floor(next() * (text.length > 500 ? 200 : 9)));
        const now: Reading = read(text.slice(0, end), true, before);
        expect({ end, text, blocks: shapes(now) }).toEqual({
          end,
          text,
          blocks: shapes(read(text.slice(0, end), true)),
        });
        before = now;
      }
    }
  });

  it("slowly_ends_the_same", () => {
    const text = Array.from({ length: 13_000 }, (_, i) => `- 항목 ${i} **굵게**`).join("\n");
    expect(new TextEncoder().encode(text).length).toBeGreaterThan(300 * 1024);
    const steps = readSlowly(text, false);
    let yields = 0;
    let step = steps.next();
    for (; !step.done; step = steps.next()) yields++;
    expect(yields).toBeGreaterThan(100);
    expect(shapes(step.value)).toEqual(shapes(read(text, false)));
  });
});
