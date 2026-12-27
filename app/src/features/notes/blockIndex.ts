import type { ReadBlock } from "./readMarks";

const indices = new WeakMap<readonly ReadBlock[], { at: number; index: number }[]>();

export function invalidateBlocks(blocks: readonly ReadBlock[]) {
  indices.delete(blocks);
}

/** HTML tables can move markers out of source order. Keep their actual
 * page indices as well as the sorted offsets, and choose the last tie. */
export function bySource(blocks: readonly ReadBlock[]) {
  let sorted = indices.get(blocks);
  if (!sorted) {
    sorted = blocks.map(({ at }, index) => ({ at, index })).sort((a, b) => a.at - b.at);
    indices.set(blocks, sorted);
  }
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
        const { index } = sorted[i]!;
        if (shown(index)) return index;
      }
      return -1;
    },
  };
}
