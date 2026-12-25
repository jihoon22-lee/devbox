import type { Choice, DatabaseChange, DatabaseDefinition, Field, Filter, Sort, View } from "../../../rpc/gen/rpc";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import type { DraftFilter } from "./FilterRows";
import type { DraftSort } from "./SortRows";

const equal = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const unique = (values: string[]) => [...new Set(values)];

// Keep the current positions of unrelated items. Only reorder the slots the user moved.
export function mergeOrder<T>(before: T[], local: T[], remote: T[]): T[] {
  const next = remote.filter((id) => !before.includes(id) || local.includes(id));
  const old = before.filter((id) => next.includes(id));
  const wanted = local.filter((id) => old.includes(id));
  const moved = wanted.filter((id, i) => id !== old[i]);
  let at = 0;
  const merged = next.map((id) => (moved.includes(id) ? moved[at++]! : id));
  for (const [i, id] of local.entries()) {
    if (before.includes(id) || merged.includes(id)) continue;
    const anchor = local.slice(i + 1).find((other) => merged.includes(other));
    merged.splice(anchor === undefined ? merged.length : merged.indexOf(anchor), 0, id);
  }
  return merged;
}

export type DraftChoice = { id: number; name: string; value?: string };

export function mergeChoices(base: Choice[], draft: DraftChoice[], now: Choice[]) {
  const ids = base.map((c) => c.value);
  const order = mergeOrder<string | number>(
    ids,
    draft.map((c) => c.value ?? c.id),
    now.map((c) => c.value),
  );
  return order.map((id): DraftChoice => {
    const local = draft.find((c) => (c.value ?? c.id) === id);
    const old = base.find((c) => c.value === id);
    const remote = now.find((c) => c.value === id);
    if (!local) return { ...remote!, id: now.indexOf(remote!) };
    if (old && remote && local.name === old.name) return { ...local, name: remote.name };
    return local;
  });
}

type Line = DraftFilter | DraftSort;
export function strip<T extends Line>({ origin, ...item }: T) {
  return item;
}
const signature = (item: Line) => ("op" in item ? [item.key, item.op, item.value] : [item.key, item.dir]);
const same = (a: Line, b: Line) => equal(signature(a), signature(b));
export function indexed<T>(items: T[]) {
  return items.map((item, origin) => ({ ...item, origin }));
}

// Map the previous revision's list indices to current ones. Reserve exact matches first.
// Repeated lines are indistinguishable after a concurrent edit, so don't guess which changed.
function matchLines(before: Line[], now: Line[]) {
  const found = new Map<number, number>();
  const free = new Set(now.map((_, i) => i));
  if (before.length === now.length && before.every((line, i) => same(line, now[i]!))) {
    before.forEach((_, i) => found.set(i, i));
    return found;
  }
  const tests = [
    same,
    // An operator can change. Only pair remaining keys that are unique on both sides.
    (a: Line, b: Line) => a.key === b.key,
  ];
  for (const test of tests) {
    for (const [i, old] of before.entries()) {
      if (found.has(i)) continue;
      const candidates = [...free].filter((n) => test(old, now[n]!));
      if (candidates.length !== 1) continue;
      const index = candidates[0]!;
      if (before.some((other, j) => j !== i && !found.has(j) && test(other, now[index]!))) continue;
      found.set(i, index);
      free.delete(index);
    }
  }
  return found;
}

function mergeLines<T extends Line>(before: T[], draft: T[], now: T[]) {
  const matched = matchLines(before, now);
  const remote = indexed(now);
  const local = draft.map((item) => item.origin);
  const moved = local.some(
    (index, i) => index !== undefined && local.slice(0, i).some((other) => other !== undefined && other > index),
  );
  const remoteIds = now.map((_, i) => i);
  const oldIds = before.map((_, i) => matched.get(i)).filter((i) => i !== undefined);
  const localIds: number[] = [];
  const extras = new Map<number, T>();
  let ambiguous = false;
  for (const [i, old] of before.entries()) {
    if (matched.has(i)) continue;
    const item = draft.find((d) => d.origin === i);
    if ((!item || !same(item, old) || moved) && now.some((n, j) => !oldIds.includes(j) && n.key === old.key))
      ambiguous = true;
  }
  for (const [i, item] of draft.entries()) {
    const old = item.origin === undefined ? undefined : before[item.origin];
    const index = item.origin === undefined ? undefined : matched.get(item.origin);
    if (index === undefined) {
      if (!old || !same(item, old)) {
        const newId = -1 - i;
        extras.set(newId, { ...item, origin: undefined });
        localIds.push(newId);
      }
      continue;
    }
    localIds.push(index);
    if (!old || same(item, old)) continue;
    const current = remote[index]!;
    let merged: Line = item;
    if ("dir" in item && "dir" in old && "dir" in current) {
      merged = {
        key: item.key === old.key ? current.key : item.key,
        dir: item.dir === old.dir ? current.dir : item.dir,
      };
    } else if ("op" in item && "op" in old && "op" in current && item.key === old.key && item.op === old.op) {
      const initial = old.value;
      const latest = current.value;
      const edited = item.value;
      if (Array.isArray(initial) && Array.isArray(edited) && Array.isArray(latest)) {
        const value =
          item.op === "between"
            ? edited.map((end, i) => (end === initial[i] ? latest[i]! : end))
            : mergeOrder(unique(initial), unique(edited), unique(latest));
        merged = { ...current, value };
      } else if (typeof latest === "string" && typeof edited === "string") {
        merged = { ...current, value: edited };
      } else {
        // The new condition may not take a value. Leave the user's input available to copy.
        ambiguous = true;
      }
    }
    remote[index] = { ...merged, origin: index } as T & { origin: number };
  }
  const items = mergeOrder(oldIds, localIds, remoteIds).map((id) => extras.get(id) ?? remote[id]!);
  return { items, ambiguous };
}
export function mergeFilters(before: Filter[], draft: DraftFilter[], now: Filter[]) {
  return mergeLines<DraftFilter>(before, draft, now);
}
export function mergeSort(before: Sort[], draft: DraftSort[], now: Sort[]) {
  return mergeLines<DraftSort>(before, draft, now);
}

const describe = (value: unknown): string => {
  if (value === undefined) return "없음";
  if (Array.isArray(value)) return value.map(describe).join(", ") || "없음";
  return visible(String(value));
};
function describeView(view: View, condition: (row: Filter) => string) {
  const filters = view.filters.map((row) =>
    [row.key, condition(row), row.value]
      .filter((x) => x !== undefined)
      .map(describe)
      .join(" "),
  );
  return [
    describe(view.name),
    "표시 " + describe(view.columns),
    "묶음 " + describe(view.groupBy),
    "필터 " + (filters.join(", ") || "없음"),
    "정렬 " + describe(view.sort.map((s) => s.key + " " + (s.dir === "asc" ? "오름차순" : "내림차순"))),
  ].join(" · ");
}
function describeField(field: Field) {
  return [
    visible(field.name),
    ...(field.options ?? []).map((o) => visible(o.name) + " (" + visible(o.value) + ")"),
  ].join(" · ");
}
export function differences(before: DatabaseDefinition, now: DatabaseDefinition, condition: (row: Filter) => string) {
  const changes: string[] = [];
  function diff<T>(old: T[], fresh: T[], label: string, key: (item: T) => string, format: (item: T) => string) {
    for (const id of new Set([...old.map(key), ...fresh.map(key)])) {
      const a = old.find((item) => key(item) === id);
      const b = fresh.find((item) => key(item) === id);
      if (!equal(a, b))
        changes.push(label + " " + visible(id) + " · " + (a ? format(a) : "없음") + " → " + (b ? format(b) : "없음"));
    }
  }
  diff(
    before.views,
    now.views,
    "보기",
    (v) => v.id,
    (view) => describeView(view, condition),
  );
  diff(before.fields, now.fields, "속성", (f) => f.key, describeField);
  return changes;
}

/** A changed setting is only an overlap if both revisions differ from the opening one and each other. */
export function overlaps(before: DatabaseDefinition, now: DatabaseDefinition, edit: DatabaseChange) {
  const result: string[] = [];
  const check = (label: string, was: unknown, mine: unknown, theirs: unknown) => {
    if (!equal(mine, was) && !equal(was, theirs) && !equal(mine, theirs)) result.push(label);
  };
  if (edit.kind === "set_view") {
    const old = before.views.find((v) => v.id === edit.view.id);
    const latest = now.views.find((v) => v.id === edit.view.id);
    if (old && latest) {
      for (const [key, label] of [
        ["name", "보기 이름"],
        ["groupBy", "묶음"],
        ["columns", "표시할 속성"],
        ["filters", "필터"],
        ["sort", "정렬"],
      ] as const)
        check(label, old[key], edit.view[key], latest[key]);
    }
  } else if (edit.kind === "rename_field" || edit.kind === "set_options") {
    const old = before.fields.find((f) => f.key === edit.key);
    const latest = now.fields.find((f) => f.key === edit.key);
    if (old && latest) {
      if (edit.kind === "rename_field") check("속성 이름", old.name, edit.name, latest.name);
      else check("선택지", old.options, edit.options, latest.options);
    }
  }
  return result;
}
