import { describe, expect, test } from "vitest";
import { emptyLayout, findPane, type Layout, LIMITS, openPane, pinTab, targetsIn } from "./layout";
import { decode, encode } from "./saved";
import { type Target, targetKey } from "./target";
import { checkLayout } from "./test-layout";

const t = (id: string): Target => ({ kind: "terminal", id });
const k = (id: string) => targetKey(t(id));
const leaf = (id: string) => ({ kind: "leaf", target: t(id) });
const split = (a: unknown, b: unknown, ratio: unknown = 0.5, dir = "row") => ({ kind: "split", dir, ratio, a, b });
const tab = (id: unknown, root: unknown, more: object = {}) => ({ id, focused: "", root, ...more });
const raw = (tabs: unknown[], more: object = {}) => JSON.stringify({ version: 1, tabs, ...more });

function read(text: string): Layout {
  const layout = decode(text)!;
  checkLayout(layout);
  return layout;
}
const names = (layout: Layout) => layout.tabs.map((tab) => targetsIn(tab.root).map((x) => targetKey(x).slice(9)));
function open(layout: Layout, target: Target, place: "tab" | "preview" | "right" | "down" = "tab"): Layout {
  const next = openPane(layout, target, { place, show: true });
  if (typeof next === "string") throw new Error(next);
  return next;
}

test("only targets, order, ratios, focus and pins are written, and they read back", () => {
  let layout = open(open(emptyLayout(), t("A")), t("B"), "right");
  layout = open(layout, { kind: "document", root: "vault", path: "a.md" });
  layout = pinTab(layout, layout.active!, true);
  const text = encode(layout);
  const [pinned, other] = layout.tabs;
  expect(JSON.parse(text)).toEqual({
    version: 1,
    active: pinned!.id,
    tabs: [
      {
        id: pinned!.id,
        pinned: true,
        focused: pinned!.focused,
        root: { kind: "leaf", target: { kind: "document", root: "vault", path: "a.md" } },
      },
      { id: other!.id, focused: k("B"), root: split(leaf("A"), leaf("B")) },
    ],
  });
  const again = read(text);
  expect(encode(again)).toBe(text);
  expect(again.recent).toEqual([pinned!.id, other!.id]);
});

test("pane ids are given anew from the left and the top", () => {
  const layout = read(raw([tab("t", split(split(leaf("A"), leaf("B")), leaf("C")))]));
  const ids = ["A", "B", "C"].map((id) => findPane(layout, k(id))!.id);
  expect(ids).toEqual([...ids].sort((a, b) => a - b));
});

test("a preview tab and empty panes are left out, and the tab used before is active", () => {
  let layout = open(open(emptyLayout(), t("A")), t("B"));
  layout = open(layout, { kind: "empty", id: "e" }, "right");
  const [first, second] = layout.tabs.map((tab) => tab.id);
  layout = open(layout, t("A"));
  layout = open(layout, t("B"));
  layout = open(layout, t("P"), "preview");
  const text = encode(layout);
  expect(JSON.parse(text).active).toBe(second);
  expect(read(text).tabs.map((tab) => tab.id)).toEqual([first, second]);
  expect(names(read(text))).toEqual([["A"], ["B"]]);
});

test("only the chosen targets are written", () => {
  let layout = open(open(emptyLayout(), t("A")), { kind: "run", id: "r" }, "right");
  layout = open(layout, { kind: "document", root: "vault", path: "a.md" });
  const shells = read(encode(layout, (target) => target.kind === "terminal"));
  expect(names(shells)).toEqual([["A"]]);
  expect(shells.tabs[0]!.focused).toBe(k("A"));
  expect(shells.active).toBe(shells.tabs[0]!.id);
});

test("an empty layout reads back", () => {
  expect(read(encode(emptyLayout()))).toEqual(emptyLayout());
});

describe("reading what cannot be used", () => {
  test.each([
    ["not JSON", "{"],
    ["not an object", "[]"],
    ["null", "null"],
    ["tabs that are no list", '{"version":1,"tabs":{}}'],
    ["another version", '{"version":2,"tabs":[]}'],
    ["no version", '{"tabs":[]}'],
  ])("%s is unreadable as a whole", (_, text) => {
    expect(decode(text)).toBeUndefined();
  });

  test("a misshapen pane is left out and its neighbour takes the place", () => {
    const broken = [null, 3, {}, { kind: "leaf" }, { kind: "leaf", target: { kind: "terminal" } }, { kind: "split" }];
    for (const bad of broken) {
      const layout = read(raw([tab("t", split(leaf("A"), split(bad, leaf("B"))))]));
      expect(names(layout)).toEqual([["A", "B"]]);
      expect(layout.tabs[0]!.root).toMatchObject({ kind: "split", b: { kind: "leaf" } });
    }
    expect(names(read(raw([tab("x", { kind: "leaf" }), tab("y", leaf("A"))])))).toEqual([["A"]]);
  });

  test("a target that came before is left out", () => {
    const layout = read(raw([tab("1", split(leaf("A"), leaf("A"))), tab("2", split(leaf("A"), leaf("B")))]));
    expect(names(layout)).toEqual([["A"], ["B"]]);
  });

  test("an unknown kind keeps its place and is written back as it was", () => {
    const newer = { kind: "chat", thread: "7", extra: { deep: [1] } };
    const text = raw([tab("t", split({ kind: "leaf", target: newer }, leaf("A")))]);
    const layout = read(text);
    expect(targetsIn(layout.tabs[0]!.root)[0]).toEqual({ kind: "unknown", raw: newer });
    expect(JSON.parse(encode(layout)).tabs[0].root.a).toEqual({ kind: "leaf", target: newer });
  });

  test("an empty or repeated tab id gets a new one", () => {
    const layout = read(raw([tab("same", leaf("A")), tab("same", leaf("B")), tab("", leaf("C")), tab(4, leaf("D"))]));
    const ids = layout.tabs.map((tab) => tab.id);
    expect(ids[0]).toBe("same");
    expect(new Set(ids).size).toBe(4);
    expect(ids.every(Boolean)).toBe(true);
  });

  test.each([
    ["half", 0.5],
    [null, 0.5],
    [undefined, 0.5],
    [0.01, 0.15],
    [7, 0.85],
    [0.3, 0.3],
  ])("the ratio %s becomes %s", (ratio, expected) => {
    const layout = read(raw([tab("t", split(leaf("A"), leaf("B"), ratio))]));
    expect(layout.tabs[0]!.root).toMatchObject({ ratio: expected });
  });

  test("a focus outside the tab and a missing active tab fall back to the first", () => {
    const tabs = [tab("1", split(leaf("A"), leaf("B")), { focused: k("C") }), tab("2", leaf("C"))];
    for (const active of [undefined, "gone", 3]) {
      const layout = read(raw(tabs, { active }));
      expect(layout.tabs[0]!.focused).toBe(k("A"));
      expect(layout.active).toBe("1");
    }
  });

  test("pinned tabs are put in front", () => {
    const layout = read(raw([tab("1", leaf("A")), tab("2", leaf("B"), { pinned: true })]));
    expect(names(layout)).toEqual([["B"], ["A"]]);
  });

  test("over 64 tabs or 128 panes the first ones stay", () => {
    const tabs = read(raw(Array.from({ length: 70 }, (_, index) => tab(`${index}`, leaf(`${index}`)))));
    expect(names(tabs).flat()).toEqual(Array.from({ length: LIMITS.tabs }, (_, index) => `${index}`));
    const many = Array.from({ length: 10 }, (_, at) => {
      let root: unknown = leaf(`${at}-0`);
      for (let index = 1; index < 16; index++) root = split(root, leaf(`${at}-${index}`));
      return tab(`${at}`, root);
    });
    const panes = names(read(raw(many))).flat();
    expect(panes).toHaveLength(LIMITS.panes);
    expect(panes.at(-1)).toBe("7-15");
  });

  test("deeper than 16 the first pane of the branch stays", () => {
    let root: unknown = leaf("0");
    for (let index = 1; index <= 20; index++) root = split(root, leaf(`${index}`));
    const layout = read(raw([tab("t", root)]));
    expect(names(layout)[0]).toEqual(["0", ...Array.from({ length: 16 }, (_, index) => `${index + 5}`)]);
  });

  test("nesting too deep to walk is unreadable", () => {
    let root = JSON.stringify(leaf("0"));
    root = `${'{"kind":"split","a":'.repeat(100_000)}${root}${"}".repeat(100_000)}`;
    expect(decode(`{"version":1,"tabs":[{"id":"t","root":${root}}]}`)).toBeUndefined();
  });
});
