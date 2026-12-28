import { type Input, Parser, TreeFragment } from "@lezer/common";

const STEP = 2048;

/**
 * The Markdown parser reuses groups of blocks up to a quarter of the distance already read.
 * An entire unchanged prefix in one fragment starts at zero, so each block gets copied individually
 * and the nested language parser must check all of them again. Give the parser a few shorter runs
 * near the start. Later runs can then reuse progressively larger groups, including their code trees.
 */
function runs(input: Input, fragments: readonly TreeFragment[]) {
  const result: TreeFragment[] = [];
  for (const fragment of fragments) {
    const { to, tree, offset, openEnd } = fragment;
    let { from, openStart } = fragment;
    for (let at = Math.max(STEP, from * 4); at + STEP < to; at *= 4) {
      if (at <= from) continue; // A long blank gap may have placed the last cut beyond this target.
      const block = tree.topNode.childAfter(at + offset);
      if (!block) break;
      const end = block.to - offset;
      if (end + 2 >= to) break;
      // Open fragment ends force one block to be parsed again. Cut at short, complete blocks only.
      if (block.to - block.from > STEP || input.read(end, end + 2) !== "\n\n") continue;
      result.push(new TreeFragment(from, end + 1, tree, offset, openStart, true));
      from = end + 1;
      openStart = true;
    }
    result.push(from === fragment.from ? fragment : new TreeFragment(from, to, tree, offset, openStart, openEnd));
  }
  return result;
}

export class NoteParser extends Parser {
  constructor(private readonly markdown: Parser) {
    super();
  }

  createParse(input: Input, fragments: readonly TreeFragment[], ranges: readonly { from: number; to: number }[]) {
    const split =
      input.length >= 64 * 1024 && ranges.length === 1 && ranges[0]?.from === 0 && ranges[0].to === input.length;
    return this.markdown.createParse(input, split ? runs(input, fragments) : fragments, ranges);
  }
}
