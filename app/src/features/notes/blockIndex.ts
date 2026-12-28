import type { ReadBlock } from "./readMarks";

type SourceOrder = { at: number; index: number }[] | null;
const indices = new WeakMap<readonly ReadBlock[], SourceOrder>();

function sourceOrder(blocks: readonly ReadBlock[]): SourceOrder {
  for (let i = 1; i < blocks.length; i++) {
    if (blocks[i - 1]!.at > blocks[i]!.at)
      return blocks.map(({ at }, index) => ({ at, index })).sort((a, b) => a.at - b.at);
  }
  return null;
}

export function invalidateBlocks(blocks: readonly ReadBlock[]) {
  indices.delete(blocks);
}

/** Ordered lookups use the live array. Invalidate and get a new lookup after changes.
 * Tables can move marks, so keep page indices when sorting and choose the last tie. */
export function bySource(blocks: readonly ReadBlock[]) {
  let order = indices.get(blocks);
  if (order === undefined) {
    order = sourceOrder(blocks);
    indices.set(blocks, order);
  }
  const sorted = order ?? blocks;
  const firstAfter = (pos: number) => {
    let start = 0,
      end = sorted.length;
    while (start < end) {
      const mid = (start + end) >>> 1;
      if (sorted[mid]!.at <= pos) start = mid + 1;
      else end = mid;
    }
    return start;
  };
  return {
    next: (pos: number) => sorted[firstAfter(pos)]?.at,
    lastShown(pos: number, shown: (index: number) => boolean) {
      for (let i = firstAfter(pos) - 1; i >= 0; i--) {
        const index = order ? order[i]!.index : i;
        if (shown(index)) return index;
      }
      return -1;
    },
  };
}
