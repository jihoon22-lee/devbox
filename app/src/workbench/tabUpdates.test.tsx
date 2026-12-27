import { act, cleanup, fireEvent } from "@testing-library/react";
import { isValidElement } from "react";
import * as tooltips from "../ui/Tooltip";
import * as labels from "./labels";
import { activateTab, LIMITS, newLeaf } from "./layout";
import { arranged } from "./saved";
import { resetWorkbench } from "./store";
import { change, renderArea, run, section } from "./test-kinds";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  resetWorkbench();
});

async function setup() {
  const names = vi.spyOn(labels, "useLabels");
  const titles = vi.spyOn(labels, "tabTitles");
  const tool = vi.spyOn(tooltips, "Tooltip");
  const tabs = Array.from({ length: LIMITS.tabs }, (_, index) => {
    const id = String(index);
    return { id, root: newLeaf(run(id)), focused: `run:${id}` };
  });
  resetWorkbench(arranged(tabs, "0"));
  await act(async () => {
    renderArea();
  });
  const buttons = [...document.querySelectorAll<HTMLButtonElement>("[data-tab-id]")];
  const updated = () =>
    tool.mock.calls.flatMap(([{ children }]) =>
      isValidElement<{ "data-tab-id"?: string }>(children) ? (children.props["data-tab-id"] ?? []) : [],
    );
  expect(updated().length).toBeGreaterThanOrEqual(tabs.length);
  names.mockClear();
  titles.mockClear();
  tool.mockClear();
  return { names, titles, buttons, updated };
}

test("switching tabs reuses the row labels and updates just the two changed buttons", async () => {
  const { names, titles, buttons, updated } = await setup();
  for (let n = 1; n <= 12; n++) {
    change((layout) => activateTab(layout, String(n)));
    expect(updated().slice(-2)).toEqual([String(n - 1), String(n)]);
  }
  expect(section("run:0")).toBeNull();
  expect(section("run:12")).toBeInTheDocument();
  expect(buttons[12]).toHaveAttribute("aria-selected", "true");
  expect(names.mock.calls).toHaveLength(0);
  expect(titles.mock.calls).toHaveLength(0);
  expect(updated()).toHaveLength(24);
});

test("moving the tab cursor leaves every other tab alone and keeps its pane", async () => {
  const { buttons, updated } = await setup();
  const current = section("run:0");
  fireEvent.keyDown(buttons[0]!, { key: "End" });
  expect(buttons.at(-1)).toHaveFocus();
  expect(buttons[0]).toHaveAttribute("aria-selected", "true");
  expect(section("run:0")).toBe(current);
  expect(updated()).toEqual(["0", String(buttons.length - 1)]);
});
