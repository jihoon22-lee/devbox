import { expect, test } from "vitest";
import { bySource, invalidateBlocks } from "./blockIndex";
import type { ReadBlock } from "./readMarks";

const block = (at: number): ReadBlock => ({ at, element: document.createElement("p") });

test("ordered source lookups keep page order without deriving a second array", () => {
  let copies = 0;
  class Marks extends Array<ReadBlock> {
    static get [Symbol.species]() {
      copies++;
      return Array;
    }
  }
  const rows = new Marks(...[3, 5, 5, 8, 21].map(block));
  const index = bySource(rows);
  expect(index.next(2)).toBe(3);
  expect(index.next(5)).toBe(8);
  expect(index.next(21)).toBeUndefined();
  expect(index.lastShown(5, () => true)).toBe(2);
  expect(index.lastShown(5, (i) => i !== 2)).toBe(1);
  expect(index.lastShown(4, () => false)).toBe(-1);
  expect(bySource(rows).next(8)).toBe(21);
  expect(copies, "derived arrays for ordered marks").toBe(0);
});

test("a table inversion preserves the last visible tie and refreshes when marks change in place", () => {
  const rows = [2, 10, 22, 32].map(block);
  expect(bySource(rows).next(10)).toBe(22);
  rows.splice(0, rows.length, ...[32, 10, 2, 10].map(block));
  invalidateBlocks(rows);
  const table = bySource(rows);
  expect(table.next(2)).toBe(10);
  expect(table.next(10)).toBe(32);
  expect(table.lastShown(31, () => true)).toBe(3);
  expect(table.lastShown(31, (i) => i !== 3)).toBe(1);
  expect(table.lastShown(32, (i) => i === 2)).toBe(2);
  expect(rows.map(({ at }) => at)).toEqual([32, 10, 2, 10]);
  rows.splice(0, rows.length, ...[1, 2, 3].map(block));
  invalidateBlocks(rows);
  expect(bySource(rows).next(2)).toBe(3);
  expect(bySource(rows).lastShown(1, () => true)).toBe(0);
  rows.length = 0;
  invalidateBlocks(rows);
  expect(bySource(rows).next(-1)).toBeUndefined();
  expect(bySource(rows).lastShown(0, () => true)).toBe(-1);
});
