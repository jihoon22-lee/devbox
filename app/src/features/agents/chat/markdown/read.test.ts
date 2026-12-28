import { describe, expect, it, vi } from "vitest";
import { parser } from "./parser";
import { type Block, type Reading, read, readSlowly } from "./read";
import { document, random } from "./test-random";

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

/** The text without white space and fence marks, which a code block leaves out. */
const bare = (text: string) => text.replace(/[\s`~]/g, "");

/** What the blocks hold, in their order. */
function told(reading: Reading) {
  const parts = reading.blocks.map((block) => {
    switch (block.kind) {
      case "node":
        return block.text.slice(block.node.from, block.node.to);
      case "items":
        return block.text.slice(block.items[0]?.from, block.items.at(-1)?.to);
      case "table":
        return block.text.slice(block.node.from, block.node.to) + (block.rest?.text ?? "");
      case "code":
        return block.info + block.code;
      default:
        return block.text;
    }
  });
  return bare(parts.join("\n"));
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

  it("parses only the tail of a continuing list and keeps its source offsets", () => {
    const text = list(5_000) + "\n";
    const before = read(text, true);
    const parse = vi.spyOn(parser, "startParse");
    const after = read(text + "- [끝][ref]\n", true, before);
    const lengths = parse.mock.calls.map(([input]) => input.length);
    parse.mockRestore();
    expect(lengths).toHaveLength(1);
    expect(lengths[0]).toBeLessThan(2000);
    expect(after.chunks[0]).toBe(before.chunks[0]);
    expect(shapes(after)).toEqual(shapes(read(after.text, true)));
    const { now } = grow(after, after.text + "\n[ref]: https://example.org\n");
    const tail = now.blocks.at(-2);
    expect(tail?.kind === "items" && tail.refs.get("ref")).toBe("https://example.org");
  });

  it("continues ordered groups through nested content and the end of the list", () => {
    let text = "앞\n\n" + "7. 글\n   - 속\n".repeat(161);
    let before = read(text, true);
    for (const more of ["   - [끝](https://example.org)\n", "1. 다음\n".repeat(41), "\n# 끝\n", "글"]) {
      text += more;
      const { now } = grow(before, text, true);
      const numbers = (reading: Reading) => reading.blocks.map((b) => b.kind === "items" && b.start);
      expect(numbers(now)).toEqual(numbers(read(text, true)));
      before = now;
    }
  });

  it("a_saved_row_does_not_start_over", () => {
    const text = `# 제목\n\n${list(100)}\n\n\`\`\`\n코드\n\`\`\`\n| a |\n|---|\n${"| 1 |\n".repeat(250)}\n${"*a".repeat(3000)}`;
    const before = read(text, true);
    const now = read(`${text} `.slice(0, -1), true, before);
    expect(now.blocks).toHaveLength(before.blocks.length);
    now.blocks.forEach((block, i) => expect(block).toBe(before.blocks[i]));
    now.chunks.forEach((chunk, i) => expect(chunk).toBe(before.chunks[i]));
  });

  it("does not retain successive maps of unrelated reference definitions in a streamed answer", () => {
    let reading = read("", true);
    const count = 240;
    for (let i = 0; i < count; i++) {
      reading = read(`${reading.text}[ref${i}]: /target/${i}\n\n문단 ${i}\n\n[글][ref${i}]\n\n`, true, reading);
    }
    const maps = new Set(reading.blocks.flatMap((block) => ("refs" in block ? [block.refs] : [])));
    expect([...maps].reduce((sum, refs) => sum + refs.size, 0)).toBeLessThanOrEqual(count);
    const links = reading.blocks.flatMap((block) =>
      block.kind === "node" && block.node.name === "Paragraph" && block.text.startsWith("[글]") ? [block.refs] : [],
    );
    expect(links.length).toBe(count);
    for (const [i, refs] of links.entries()) expect(refs.get(`ref${i}`)).toBe(`/target/${i}`);
  });

  it("resolves late definitions without changing prior or unrelated blocks", () => {
    const first = read("![그림][별명]\n\n[https://example.org][별명]\n\n[무관]\n\n", true);
    const last = read(first.text + "[별명]: /target\n\n[다른 이름]: /other\n\n", true, first);
    for (const index of [0, 1]) {
      const old = first.blocks[index]!;
      const next = last.blocks[index]!;
      expect("refs" in old && old.refs.size).toBe(0);
      expect("refs" in next && [...next.refs]).toEqual([["별명", "/target"]]);
    }
    expect(last.blocks[2]).toBe(first.blocks[2]);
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
    const chunks = [
      "[글][ref] 와 [x]\n\n",
      `${list(90)}\n`,
      `| a |\n|---|\n${"| 1 |\n".repeat(230)}`,
      "[ref]: /u\n",
      "```\n코드\n```\n",
    ];
    for (let doc = 0; doc < 250; doc++) {
      const long = doc % 2 ? 60 : undefined;
      const text =
        doc % 10
          ? document(next)
          : chunks.map(() => chunks[Math.floor(next() * chunks.length)]).join("\n") + document(next);
      let before: Reading | undefined;
      for (let end = 0; end < text.length; ) {
        end = Math.min(text.length, end + 1 + Math.floor(next() * (text.length > 500 ? 200 : 9)));
        const now: Reading = read(text.slice(0, end), true, before, long);
        expect({ end, text, blocks: shapes(now) }).toEqual({
          end,
          text,
          blocks: shapes(read(text.slice(0, end), true, undefined, long)),
        });
        before = now;
      }
    }
  });

  it("reads the same blocks and links however long pieces are cut", () => {
    const next = random(5);
    const parts = [
      "[글][ref] 와 [x]\n",
      "[ref]: /first\n",
      "[x]: /x\n",
      "[ref]: /second\n",
      "## 제목\n",
      "- 하나\n- 둘\n",
    ];
    const told = (reading: Reading) =>
      reading.blocks.map((block) => [
        block.kind,
        block.key,
        block.kind === "node" ? [block.node.to - block.node.from, block.node.toTree().toString()] : null,
        "refs" in block ? [block.refs.get("ref"), block.refs.get("x")] : null,
      ]);
    for (let doc = 0; doc < 100; doc++) {
      const text = Array.from({ length: 12 }, () => parts[Math.floor(next() * parts.length)]).join("\n");
      let before: Reading | undefined;
      for (let end = 0; end < text.length; ) {
        end = Math.min(text.length, end + 1 + Math.floor(next() * 40));
        const now: Reading = read(text.slice(0, end), true, before, 0);
        const whole = read(text.slice(0, end), true, undefined, Number.POSITIVE_INFINITY);
        expect({ text, end, blocks: told(now) }).toEqual({ text, end, blocks: told(whole) });
        expect(now.chunks.flat()).toEqual(now.blocks);
        expect(now.chunks.map((chunk) => chunk.length)).toEqual(whole.chunks.map((chunk) => chunk.length));
        before = now;
      }
    }
  });

  it("skips finished pieces while stepping through a mixed answer", () => {
    const text = "[처음][ref]\n\n" + "문단\n\n```\nx\n```\n\n".repeat(500) + "끝";
    const before = read(text, true);
    const steps = readSlowly(text + "에 더", true, before);
    let step = steps.next();
    let visits = 0;
    while (!step.done) {
      visits++;
      step = steps.next();
    }
    expect(visits).toBeLessThan(5);
    expect(step.value.chunks[0]).toBe(before.chunks[0]);
    const { now } = grow(step.value, step.value.text + "\n\n[ref]: https://example.org\n");
    const first = now.blocks[0];
    expect(first?.kind === "node" && first.refs.get("ref")).toBe("https://example.org");
  });

  it("does not parse finished pieces again", () => {
    const text = "문단 하나 **굵게** 입니다.\n\n".repeat(20_000);
    const before = read(text, true);
    const parse = vi.spyOn(parser, "startParse");
    const { now, made } = grow(before, `${text}한 줄`, true);
    // `grow` reads once on top of `before` and once from the start.
    const lengths = parse.mock.calls.map(([input]) => input.length);
    parse.mockRestore();
    expect(lengths[0]).toBeLessThan(40_000);
    expect(made.length).toBeLessThanOrEqual(2);
    expect(now.chunks.filter((chunk, i) => chunk !== before.chunks[i])).toHaveLength(1);
  });

  it.each(["<div>", "<!--"])("keeps rows that the grammar reads as part of %s", (opening) => {
    const text = `${opening}\n| a | b |\n|---|---|\n${"| 1 | 2 |\n".repeat(230)}`;
    const reading = read(text, false);
    expect(reading.blocks.map((block) => block.kind)).toEqual(["node", "text"]);
    expect(reading.blocks[1]).toMatchObject({ text: "| 1 | 2 |\n".repeat(30) });
    expect(told(reading)).toBe(bare(text));
    const before = read(text.slice(0, -40), true);
    grow(before, text, true);
  });

  it("loses no text of the source, also beside raw HTML", () => {
    const next = random(13);
    const html = ["<div>", "<!--", "<details>"];
    for (let doc = 0; doc < 400; doc++) {
      const rows = `| a | b |\n|---|---|\n${`| ${doc} | 2 |\n`.repeat(190 + Math.floor(next() * 30))}`;
      const opening = `${html[doc % html.length]}\n`;
      const parts = [document(next, html), doc % 2 ? opening : "", doc % 4 < 3 ? rows : "", document(next, html)];
      const text = parts.join("\n");
      expect({ text, told: told(read(text, false, undefined, doc % 3 ? 40 : undefined)) }).toEqual({
        text,
        told: bare(text),
      });
    }
  });

  it("yields while scanning many lines of one piece and scans only the added lines on append", () => {
    const text = "~~~ts\n" + "let value = 1;\n".repeat(2048);
    const steps = readSlowly(text, true);
    let visits = 0;
    let step = steps.next();
    for (; !step.done; step = steps.next()) visits++;
    expect(visits).toBeGreaterThanOrEqual(8);
    expect(shapes(step.value)).toEqual(shapes(read(text, true)));

    const more = readSlowly(text + "~~~\n", false, step.value);
    let end = more.next();
    visits = 0;
    for (; !end.done; end = more.next()) visits++;
    expect(visits).toBeLessThan(4);
    expect(shapes(end.value)).toEqual(shapes(read(text + "~~~\n", false)));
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

it("keeps the number of the first item of each group of an ordered list", () => {
  const numbered = (count: number) => Array.from({ length: count }, (_, i) => `${i + 7}. 항목`).join("\n");
  const starts = (reading: Reading) => reading.blocks.map((block) => block.kind === "items" && block.start);
  let reading = read(numbered(50), true);
  for (const count of [90, 91, 200]) {
    reading = read(numbered(count), true, reading);
    expect(starts(reading)).toEqual(starts(read(numbered(count), true)));
  }
  expect(starts(reading)).toEqual([7, 47, 87, 127, 167]);
});

it("retained blocks have local trees and text but stable absolute keys", () => {
  const before = read("머리말\n\n" + list(121), true);
  const text = before.text + "\n\n| a | b |\n|---|---|\n| [가][ref] | 2 |\n\n[ref]: /target\n";
  const after = read(text, false, before);
  expect(after.blocks[1]).toBe(before.blocks[1]);
  expect(told(after)).toEqual(bare(text));
  for (const block of after.blocks) {
    if (!("refs" in block)) throw Error("Missing source block");
    const root = block.kind === "items" ? block.list : block.node;
    const at = Number(block.key);
    expect(root.parent === null).toBe(true);
    expect(root.from).toBe(0);
    expect(root.to).toBe(block.text.length);
    expect(block.text).toBe(text.slice(at, at + root.to));
    if (block.kind === "items") {
      expect(block.items[0]?.from).toBe(0);
      expect(block.items.at(-1)?.to).toBe(block.text.length);
      expect(block.items.map((item) => item.toTree())).toEqual(
        root.getChildren("ListItem").map((item) => item.toTree()),
      );
    }
    if (block.kind === "table") expect(block.refs.get("ref")).toBe("/target");
  }
});
