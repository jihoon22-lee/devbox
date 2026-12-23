import { describe, expect, test } from "vitest";
import { rectsOf } from "./geometry";
import {
  activateTab,
  activePane,
  closePane,
  detachPane,
  emptyLayout,
  findPane,
  focusPane,
  keepTab,
  type Layout,
  mergeTab,
  movePane,
  moveTab,
  newLeaf,
  type OpenOptions,
  openPane,
  pinTab,
  prune,
  type Refusal,
  retarget,
  setRatio,
  targetsIn,
} from "./layout";
import { type Target, targetKey } from "./target";
import { checkLayout } from "./test-layout";

const t = (id: string): Target => ({ kind: "terminal", id });
const k = (id: string) => targetKey(t(id));
const empty = (id: string): Target => ({ kind: "empty", id });

function done(result: Layout | Refusal): Layout {
  if (typeof result === "string") throw new Error(`refused: ${result}`);
  checkLayout(result);
  return result;
}
const open = (layout: Layout, id: string, options: Partial<OpenOptions> = {}) =>
  done(openPane(layout, t(id), { place: "tab", show: true, ...options }));
const tabs = (layout: Layout) => layout.tabs.map((tab) => targetsIn(tab.root).map((x) => targetKey(x).slice(9)));
const paneId = (layout: Layout, id: string) => findPane(layout, k(id))!.id;
const focused = (layout: Layout) => targetKey(activePane(layout)!);
/** [A | (B / C)], with C focused. */
function abc() {
  let layout = open(emptyLayout(), "A");
  layout = open(layout, "B", { place: "right", beside: k("A") });
  return open(layout, "C", { place: "down", beside: k("B") });
}

describe("closing", () => {
  test("the focused pane stays when another closes, and moves only when it closes itself", () => {
    expect(focused(closePane(abc(), k("A")))).toBe(k("C"));
    expect(focused(closePane(abc(), k("C")))).toBe(k("B"));
    expect(focused(closePane(focusPane(abc(), k("A")), k("A")))).toBe(k("B"));
    expect(focused(closePane(focusPane(abc(), k("B")), k("B")))).toBe(k("C"));
  });

  test("closing several at once follows the same rule", () => {
    const keep =
      (...gone: string[]) =>
      (target: Target) =>
        !gone.includes(targetKey(target));
    expect(focused(prune(abc(), keep(k("A"))))).toBe(k("C"));
    expect(focused(prune(abc(), keep(k("C"))))).toBe(k("B"));
    expect(focused(prune(abc(), keep(k("B"), k("C"))))).toBe(k("A"));
    expect(prune(abc(), keep(k("A"), k("B"), k("C")))).toEqual(emptyLayout());
  });

  test("the last pane takes its tab and the tab used before it becomes active", () => {
    let layout = open(open(open(emptyLayout(), "A"), "B"), "C");
    layout = activateTab(layout, layout.tabs[0]!.id);
    layout = done(closePane(layout, k("A")));
    expect(tabs(layout)).toEqual([["B"], ["C"]]);
    expect(focused(layout)).toBe(k("C"));
  });
});

describe("opening", () => {
  test("a new tab goes to the end and an open target is not made twice", () => {
    let layout = open(open(emptyLayout(), "A"), "B");
    expect(tabs(layout)).toEqual([["A"], ["B"]]);
    layout = open(layout, "A");
    expect(tabs(layout)).toEqual([["A"], ["B"]]);
    expect(focused(layout)).toBe(k("A"));
    expect(open(layout, "A")).toBe(layout);
    expect(open(layout, "A", { place: "preview" })).toBe(layout);
  });

  test("preview replaces the one preview tab until that tab is pinned", () => {
    let layout = open(emptyLayout(), "A", { place: "preview" });
    const id = layout.tabs[0]!.id;
    const pane = paneId(layout, "A");
    layout = open(layout, "B", { place: "preview" });
    expect(tabs(layout)).toEqual([["B"]]);
    expect(layout.tabs[0]!.id).toBe(id);
    expect(paneId(layout, "B")).not.toBe(pane);
    layout = pinTab(layout, id, true);
    layout = open(layout, "C", { place: "preview" });
    expect(tabs(layout)).toEqual([["B"], ["C"]]);
    expect(layout.tabs[1]!.preview).toBe(true);
    expect(layout.tabs[1]!.id).not.toBe(id);
  });

  test("opening a preview target as a tab keeps it, previewing it again does not", () => {
    const layout = open(emptyLayout(), "A", { place: "preview" });
    expect(open(layout, "A", { place: "preview" })).toBe(layout);
    expect(open(layout, "A").tabs[0]!.preview).toBeUndefined();
  });

  test("one shell opened right twice has one pane", () => {
    let layout = open(open(emptyLayout(), "A"), "B", { place: "right" });
    expect(tabs(layout)).toEqual([["A", "B"]]);
    expect(open(layout, "B", { place: "right" })).toBe(layout);
    layout = focusPane(layout, k("A"));
    layout = setRatio(layout, layout.tabs[0]!.id, [], 0.3);
    const again = open(layout, "B", { place: "right" });
    expect(again.tabs[0]!.root).toBe(layout.tabs[0]!.root);
    expect(focused(again)).toBe(k("B"));
  });

  test("a target of the next tab moves beside, keeping its pane, and the empty tab goes", () => {
    let layout = open(open(emptyLayout(), "A"), "B");
    const pane = paneId(layout, "B");
    layout = open(layout, "B", { place: "right", beside: k("A") });
    expect(tabs(layout)).toEqual([["A", "B"]]);
    expect(paneId(layout, "B")).toBe(pane);
    expect(focused(layout)).toBe(k("B"));
  });

  test("beside a pane that is gone, or with nothing open, right and down make a tab", () => {
    let layout = open(emptyLayout(), "A", { place: "right" });
    expect(tabs(layout)).toEqual([["A"]]);
    layout = open(layout, "B", { place: "down", beside: k("gone") });
    expect(tabs(layout)).toEqual([["A"], ["B"]]);
    layout = open(layout, "A", { place: "down", beside: k("gone") });
    expect(tabs(layout)).toEqual([["A"], ["B"]]);
    expect(focused(layout)).toBe(k("A"));
  });

  test("an empty pane takes the chosen target and its tab is kept", () => {
    let layout = open(emptyLayout(), "A", { place: "preview" });
    layout = done(openPane(layout, empty("e1"), { place: "right", show: true, fill: true }));
    const id = layout.tabs[0]!.id;
    for (const place of ["tab", "preview"] as const) {
      const filled = open(layout, "B", { place, fill: true });
      expect(tabs(filled)).toEqual([["A", "B"]]);
      expect(filled.tabs[0]!.id).toBe(id);
      expect(filled.tabs[0]!.preview).toBeUndefined();
      expect(focused(filled)).toBe(k("B"));
    }
  });

  test("filling with a target that is open elsewhere moves its pane here", () => {
    let layout = open(open(emptyLayout(), "B"), "A");
    const pane = paneId(layout, "B");
    layout = done(openPane(layout, empty("e1"), { place: "right", show: true }));
    layout = open(layout, "B", { fill: true });
    expect(tabs(layout)).toEqual([["A", "B"]]);
    expect(paneId(layout, "B")).toBe(pane);
    expect(focused(layout)).toBe(k("B"));
  });

  test("filling a shown pane counts as using its tab", () => {
    let layout = open(emptyLayout(), "A");
    layout = done(openPane(layout, empty("e1"), { place: "tab", show: true }));
    const [a, host] = layout.tabs.map((tab) => tab.id) as [string, string];
    layout = activateTab(activateTab(layout, a), host, true);
    expect(open(layout, "B", { fill: true }).recent).toEqual([host, a]);
    expect(open(layout, "B", { fill: true, show: false }).recent).toEqual([a, host]);
  });

  test("a preview tab that was filled is a normal tab", () => {
    let layout = done(openPane(emptyLayout(), empty("e1"), { place: "preview", show: true }));
    layout = open(layout, "A", { place: "preview", fill: true });
    expect(tabs(layout)).toEqual([["A"]]);
    expect(layout.tabs[0]!.preview).toBeUndefined();
  });

  test("an empty target does not fill an empty pane", () => {
    let layout = done(openPane(emptyLayout(), empty("e1"), { place: "tab", show: true }));
    layout = done(openPane(layout, empty("e2"), { place: "tab", show: true, fill: true }));
    expect(layout.tabs).toHaveLength(2);
  });
});

describe("opening without showing", () => {
  test("the active tab stays, except that the first tab becomes active", () => {
    const first = open(emptyLayout(), "A", { show: false });
    expect(first.active).toBe(first.tabs[0]!.id);
    let layout = open(first, "B", { show: false });
    expect(layout.active).toBe(first.active);
    expect(layout.recent.at(-1)).toBe(layout.tabs[1]!.id);
    expect(open(layout, "B", { show: false })).toBe(layout);
    layout = open(layout, "A", { show: false });
    expect(focused(layout)).toBe(k("A"));
  });

  test("an active preview tab is not replaced", () => {
    let layout = open(emptyLayout(), "A", { place: "preview" });
    layout = open(layout, "B", { place: "preview", show: false });
    expect(tabs(layout)).toEqual([["A"], ["B"]]);
    expect(layout.tabs[1]!.preview).toBeUndefined();
    expect(focused(layout)).toBe(k("A"));
  });

  test("a hidden preview tab is replaced in place", () => {
    let layout = open(open(emptyLayout(), "A", { place: "preview" }), "B");
    layout = open(layout, "C", { place: "preview", show: false });
    expect(tabs(layout)).toEqual([["C"], ["B"]]);
    expect(focused(layout)).toBe(k("B"));
  });

  test("right and down only place, leaving the focused pane", () => {
    let layout = open(emptyLayout(), "A", { place: "preview" });
    layout = open(layout, "B", { place: "right", show: false });
    expect(tabs(layout)).toEqual([["A", "B"]]);
    expect(layout.tabs[0]!.preview).toBeUndefined();
    expect(focused(layout)).toBe(k("A"));
    layout = open(layout, "C");
    layout = open(layout, "B", { place: "down", show: false });
    expect(tabs(layout)).toEqual([["A"], ["C", "B"]]);
    expect(focused(layout)).toBe(k("C"));
  });

  test("the only pane of the active tab is not taken away", () => {
    const layout = open(open(emptyLayout(), "A"), "B");
    expect(open(layout, "B", { place: "right", beside: k("A"), show: false })).toBe(layout);
  });
});

describe("moving", () => {
  test("panes move to any edge and keep their pane", () => {
    const layout = open(open(emptyLayout(), "A"), "B");
    const pane = paneId(layout, "B");
    for (const [edge, dir, order] of [
      ["left", "row", ["B", "A"]],
      ["right", "row", ["A", "B"]],
      ["up", "column", ["B", "A"]],
      ["down", "column", ["A", "B"]],
    ] as const) {
      const moved = done(movePane(layout, k("B"), k("A"), edge));
      expect(tabs(moved)).toEqual([order]);
      expect(moved.tabs[0]!.root).toMatchObject({ kind: "split", dir, ratio: 0.5 });
      expect(paneId(moved, "B")).toBe(pane);
      expect(focused(moved)).toBe(k("B"));
    }
    expect(movePane(layout, k("B"), k("B"), "left")).toBe(layout);
    expect(movePane(layout, k("gone"), k("A"), "left")).toBe(layout);
    expect(movePane(layout, k("B"), k("gone"), "left")).toBe(layout);
  });

  test("a pane goes to a new tab at the asked place", () => {
    const layout = abc();
    const pane = paneId(layout, "B");
    const out = done(detachPane(layout, k("B")));
    expect(tabs(out)).toEqual([["A", "C"], ["B"]]);
    expect(paneId(out, "B")).toBe(pane);
    expect(focused(out)).toBe(k("B"));
    expect(tabs(done(detachPane(layout, k("B"), 0)))).toEqual([["B"], ["A", "C"]]);
    expect(detachPane(layout, k("gone"))).toBe(layout);
    expect(detachPane(out, k("B"))).toBe(out);
    expect(tabs(done(detachPane(out, k("B"), 0)))).toEqual([["B"], ["A", "C"]]);
  });

  test("a whole tab joins beside a pane", () => {
    let layout = open(open(emptyLayout(), "D"), "A");
    layout = open(layout, "B", { place: "right" });
    const source = layout.tabs[1]!.id;
    const pane = paneId(layout, "B");
    const merged = done(mergeTab(layout, source, k("D"), "down"));
    expect(tabs(merged)).toEqual([["D", "A", "B"]]);
    expect(merged.tabs[0]!.root).toMatchObject({ dir: "column", b: { kind: "split", dir: "row" } });
    expect(paneId(merged, "B")).toBe(pane);
    expect(focused(merged)).toBe(k("B"));
    expect(mergeTab(layout, source, k("A"), "down")).toBe(layout);
    expect(mergeTab(layout, "gone", k("D"), "down")).toBe(layout);
    expect(mergeTab(layout, source, k("gone"), "down")).toBe(layout);
  });

  test("pinned tabs gather on the left and no move crosses the border", () => {
    let layout = open(open(open(emptyLayout(), "A"), "B"), "C", { place: "preview" });
    const [a, b, c] = layout.tabs.map((tab) => tab.id) as [string, string, string];
    layout = done(pinTab(layout, c, true));
    expect(tabs(layout)).toEqual([["C"], ["A"], ["B"]]);
    expect(layout.tabs[0]!.preview).toBeUndefined();
    layout = done(pinTab(layout, b, true));
    expect(tabs(layout)).toEqual([["C"], ["B"], ["A"]]);
    expect(pinTab(layout, b, true)).toBe(layout);
    expect(pinTab(layout, a, false)).toBe(layout);
    expect(moveTab(layout, a, 0)).toBe(layout);
    expect(tabs(done(moveTab(layout, c, 9)))).toEqual([["B"], ["C"], ["A"]]);
    expect(moveTab(layout, "gone", 0)).toBe(layout);
    layout = done(pinTab(layout, c, false));
    expect(tabs(layout)).toEqual([["B"], ["C"], ["A"]]);
    expect(layout.tabs[1]!.pinned).toBeUndefined();
  });

  test("moving or keeping a preview tab makes it a normal tab", () => {
    const layout = open(open(emptyLayout(), "A"), "B", { place: "preview" });
    const id = layout.tabs[1]!.id;
    expect(done(moveTab(layout, id, 0)).tabs[0]!.preview).toBeUndefined();
    const kept = done(keepTab(layout, id));
    expect(kept.tabs[1]!.preview).toBeUndefined();
    expect(keepTab(kept, id)).toBe(kept);
    expect(moveTab(layout, id, 1)).toBe(layout);
  });
});

describe("other changes", () => {
  test("retarget keeps the pane and closes another pane that had the new target", () => {
    let layout = abc();
    const pane = paneId(layout, "C");
    layout = done(retarget(layout, k("C"), t("D")));
    expect(paneId(layout, "D")).toBe(pane);
    expect(focused(layout)).toBe(k("D"));
    layout = open(layout, "E");
    layout = done(retarget(layout, k("D"), t("E")));
    expect(tabs(layout)).toEqual([["A", "B", "E"]]);
    expect(paneId(layout, "E")).toBe(pane);
    expect(retarget(layout, k("E"), t("E"))).toBe(layout);
    expect(retarget(layout, k("gone"), t("F"))).toBe(layout);
  });

  test("retarget gives the focus to the survivor when the focused pane of the active tab closes", () => {
    // [X | (Y / Z)] with Y focused.
    let layout = open(emptyLayout(), "X");
    layout = open(layout, "Y", { place: "right", beside: k("X") });
    layout = open(layout, "Z", { place: "down", beside: k("Y") });
    layout = focusPane(focusPane(layout, k("X")), k("Y"));
    const pane = paneId(layout, "X");
    layout = done(retarget(layout, k("X"), t("Y")));
    expect(tabs(layout)).toEqual([["Y", "Z"]]);
    expect(focused(layout)).toBe(k("Y"));
    expect(paneId(layout, "Y")).toBe(pane);
  });

  test("retarget activates the survivor's tab when the active tab closes with the shown pane", () => {
    const layout = open(open(open(emptyLayout(), "X"), "other"), "Y");
    const out = done(retarget(layout, k("X"), t("Y")));
    expect(tabs(out)).toEqual([["Y"], ["other"]]);
    expect(out.active).toBe(out.tabs[0]!.id);
    expect(out.recent[0]).toBe(out.tabs[0]!.id);
    expect(focused(out)).toBe(k("Y"));
  });

  test("a new pane never gets the id of another", () => {
    expect(newLeaf(t("A")).id).not.toBe(newLeaf(t("A")).id);
  });

  test("recent follows use unless asked to keep it", () => {
    const layout = open(open(open(emptyLayout(), "A"), "B"), "C");
    const [a, b, c] = layout.tabs.map((tab) => tab.id) as [string, string, string];
    expect(layout.recent).toEqual([c, b, a]);
    expect(activateTab(layout, a).recent).toEqual([a, c, b]);
    const peeked = activateTab(layout, a, true);
    expect(peeked.active).toBe(a);
    expect(peeked.recent).toBe(layout.recent);
    expect(activateTab(layout, c)).toBe(layout);
    expect(activateTab(layout, "gone")).toBe(layout);
    expect(focusPane(layout, k("C"))).toBe(layout);
    expect(focusPane(layout, k("gone"))).toBe(layout);
  });

  test("ratios stay within their bounds", () => {
    const layout = abc();
    const id = layout.tabs[0]!.id;
    const wide = setRatio(layout, id, ["b"], 20);
    expect(wide.tabs[0]!.root).toMatchObject({ ratio: 0.5, b: { ratio: 0.85 } });
    expect(setRatio(wide, id, ["b"], 0.9)).toBe(wide);
    expect(setRatio(layout, id, [], 0.01).tabs[0]!.root).toMatchObject({ ratio: 0.15 });
    expect(setRatio(layout, id, [], 0.5)).toBe(layout);
    expect(setRatio(layout, id, ["a"], 0.3)).toBe(layout);
    expect(setRatio(layout, "gone", [], 0.3)).toBe(layout);
  });

  test("nothing to prune returns the same layout", () => {
    const layout = abc();
    expect(prune(layout, () => true)).toBe(layout);
    expect(closePane(layout, k("gone"))).toBe(layout);
  });
});

describe("limits", () => {
  test("at 64 tabs a new tab is refused, a preview tab is still replaced", () => {
    let layout = open(emptyLayout(), "0", { place: "preview" });
    for (let index = 1; index < 64; index++) layout = open(layout, `${index}`);
    expect(openPane(layout, t("new"), { place: "tab", show: true })).toBe("tabs");
    expect(tabs(open(layout, "new", { place: "preview" }))[0]).toEqual(["new"]);
    const kept = keepTab(layout, layout.tabs[0]!.id);
    expect(openPane(kept, t("new"), { place: "preview", show: true })).toBe("tabs");
    const two = open(layout, "extra", { place: "right" });
    expect(detachPane(two, k("extra"))).toBe("tabs");
  });

  test("at 128 panes a split or a tab is refused", () => {
    let layout = emptyLayout();
    for (let tab = 0; tab < 8; tab++) {
      layout = open(layout, `${tab}-0`);
      for (let pane = 1; pane < 16; pane++) layout = open(layout, `${tab}-${pane}`, { place: "right" });
    }
    expect(openPane(layout, t("new"), { place: "right", show: true })).toBe("panes");
    expect(openPane(layout, t("new"), { place: "tab", show: true })).toBe("panes");
  });

  test("a split deeper than 16 is refused", () => {
    let layout = open(emptyLayout(), "0");
    for (let index = 1; index <= 16; index++) layout = open(layout, `${index}`, { place: "right" });
    expect(openPane(layout, t("new"), { place: "right", show: true })).toBe("panes");
    layout = open(layout, "other");
    expect(movePane(layout, k("other"), k("16"), "down")).toBe("panes");
    expect(mergeTab(layout, layout.tabs[1]!.id, k("16"), "down")).toBe("panes");
  });
});

/** Any later write into a layout then throws. */
function freeze<T>(value: T): T {
  if (value && typeof value === "object") {
    for (const inner of Object.values(value)) freeze(inner);
    Object.freeze(value);
  }
  return value;
}

/** A small seeded generator (mulberry32), so a failing walk can be run again. */
function random(seed: number) {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let x = Math.imul(state ^ (state >>> 15), 1 | state);
    x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x;
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
}

test("2,000 random steps keep every rule", () => {
  const seed = 20261224;
  const next = random(seed);
  const int = (n: number) => Math.floor(next() * n);
  const pick = <T>(items: readonly T[]) => items[int(items.length)]!;
  const pool: Target[] = [
    ...Array.from({ length: 200 }, (_, index) => t(`s${index}`)),
    ...Array.from({ length: 4 }, (_, index) => empty(`e${index}`)),
    { kind: "page", name: "tools" },
    { kind: "document", root: "vault", path: "a.md" },
  ];
  const ids = (layout: Layout) => new Set(layout.tabs.flatMap((tab) => rectsOf(tab.root).panes.map((pane) => pane.id)));
  const retired = new Set<number>();
  let layout = emptyLayout();
  let live = new Set<number>();
  const refused: Record<Refusal, number> = { tabs: 0, panes: 0 };
  for (let step = 0; step < 2000; step++) {
    try {
      const keys = layout.tabs.flatMap((tab) => targetsIn(tab.root).map(targetKey));
      const key = () => (keys.length && next() < 0.95 ? pick(keys) : "terminal:gone");
      const tab = () => pick(layout.tabs)?.id ?? "gone";
      const edge = () => pick(["left", "right", "up", "down"] as const);
      const actions: (() => Layout | Refusal)[] = [
        ...(["tab", "preview", "right", "down"] as const).flatMap((place) => {
          const action = () => {
            const show = next() < 0.8;
            const options = { place, show, fill: next() < 0.5, beside: next() < 0.5 ? key() : undefined };
            const result = openPane(layout, pick(pool), options);
            if (!show && layout.active && typeof result !== "string") expect(result.active).toBe(layout.active);
            return result;
          };
          // New tabs are weighted up so that the walk reaches the limits.
          return Array.from({ length: place === "tab" ? 14 : 4 }, () => action);
        }),
        () => movePane(layout, key(), key(), edge()),
        () => detachPane(layout, key(), next() < 0.5 ? int(8) : undefined),
        () => mergeTab(layout, tab(), key(), edge()),
        () => moveTab(layout, tab(), int(8)),
        () => pinTab(layout, tab(), next() < 0.5),
        () => keepTab(layout, tab()),
        () => activateTab(layout, tab(), next() < 0.5),
        () => focusPane(layout, key()),
        () => retarget(layout, key(), pick(pool)),
        () => setRatio(layout, tab(), next() < 0.5 ? [] : [pick(["a", "b"] as const)], next() * 1.4 - 0.2),
        () => closePane(layout, key()),
        () => closePane(layout, key()),
        () => {
          const gone = new Set([key(), key(), key()]);
          return prune(layout, (target) => !gone.has(targetKey(target)));
        },
      ];
      const result = pick(actions)();
      if (typeof result === "string") {
        refused[result]++;
        continue;
      }
      layout = freeze(result);
      checkLayout(layout);
      const now = ids(layout);
      for (const id of now) if (retired.has(id)) throw new Error(`pane id ${id} came back`);
      for (const id of live) if (!now.has(id)) retired.add(id);
      live = now;
    } catch (error) {
      throw new Error(`seed ${seed}, step ${step}: ${error instanceof Error ? error.message : error}`, {
        cause: error,
      });
    }
  }
  // A walk that never meets a limit would not test the refusals.
  expect(refused.tabs).toBeGreaterThan(0);
  expect(refused.panes).toBeGreaterThan(0);
});

test("the rule check names a broken rule", () => {
  const layout = abc();
  expect(() => checkLayout({ ...layout, recent: [] })).toThrow("recent");
  expect(() => checkLayout({ ...layout, active: undefined })).toThrow("active");
});
