import type { Filter, Sort } from "../../../rpc/gen/rpc";
import { indexed, mergeFilters, mergeOrder, mergeSort } from "./definitionMerge";

const title = (value: string): Filter => ({ key: "title", op: "contains", value });
test("edits identify the original item after a concurrent insertion, including on a second retry", () => {
  const before = [title("A"), title("B")];
  const local = indexed(before);
  local[1]!.value = "A";
  const now = [title("new"), ...before];
  const first = mergeFilters(before, local, now);
  expect(first.ambiguous).toBe(false);
  expect(first.items).toEqual(indexed([title("new"), title("A"), title("A")]));
  const second = mergeFilters(now, first.items, [...now, title("added")]);
  expect(second.items).toEqual(indexed([title("new"), title("A"), title("A"), title("added")]));
});
test("an ambiguous duplicate edit is blocked, not attached to a similar line", () => {
  const before = [title("A"), title("A")];
  const local = indexed(before);
  local[1]!.value = "mine";
  expect(mergeFilters(before, local, [title("A"), title("B")]).ambiguous).toBe(true);
});
test("a sort move keeps the other window's direction and added sort", () => {
  const before: Sort[] = [
    { key: "title", dir: "asc" },
    { key: "num", dir: "desc" },
  ];
  const now: Sort[] = [{ key: "title", dir: "desc" }, before[1]!, { key: "new", dir: "asc" }];
  expect(mergeSort(before, indexed(before).reverse(), now).items).toEqual(
    [1, 0, 2].map((origin) => ({ ...now[origin], origin })),
  );
});
test("reordering only moves local slots and preserves independent remote edits", () => {
  expect(mergeOrder(["a", "b", "c", "d"], ["b", "a", "c", "d"], ["a", "new", "b", "d", "c"])).toEqual([
    "b",
    "new",
    "a",
    "d",
    "c",
  ]);
});

test("changing one end of a range preserves the other window's new start", () => {
  const filter = (a: string, b: string): Filter => ({ key: "num", op: "between", value: [a, b] });
  expect(mergeFilters([filter("1", "5")], indexed([filter("1", "6")]), [filter("2", "5")]).items).toEqual(
    indexed([filter("2", "6")]),
  );
});
test("editing only the value preserves a compatible concurrent operator edit", () => {
  const now: Filter = { key: "title", op: "is", value: "A" };
  expect(mergeFilters([title("A")], indexed([title("B")]), [now]).items).toEqual(indexed([{ ...now, value: "B" }]));
  expect(mergeFilters([title("A")], indexed([title("B")]), [{ key: "title", op: "filled" }]).ambiguous).toBe(true);
});

test("a shared deletion cannot claim a surviving filter by operator", () => {
  const before = [title("A"), { ...title("B"), op: "is" as const }];
  const now = [title("B")];
  const result = mergeFilters(before, indexed(before).slice(1), now);
  expect(result.ambiguous).toBe(true);
  expect(result.items).toEqual(indexed(now));
});
test("only edited multi filters merge unique membership, preserving untouched repetitions", () => {
  const multi = (value: string[]): Filter => ({ key: "tags2", op: "all", value });
  const before = [multi(["a", "b", "a"])];
  const now = [multi(["a", "b", "a", "c", "c"])];
  expect(mergeFilters(before, indexed(before), now).items).toEqual(indexed(now));
  expect(mergeFilters(before, indexed([multi(["b", "a"])]), now).items).toEqual(indexed([multi(["b", "a", "c"])]));
});
