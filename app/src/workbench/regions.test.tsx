import { act, fireEvent, render, screen } from "@testing-library/react";
import { BottomPanel, registerBottomTab } from "../shell/BottomPanel";
import { useCommands } from "../shell/commands";
import { useLayout } from "../shell/layout";
import { SectionLayout } from "../shell/SectionLayout";
import { TooltipProvider } from "../ui";
import { Area } from "./Area";
import { openTarget } from "./open";
import { resetWorkbench } from "./store";
import { fakeKinds, run, section, Wired } from "./test-kinds";

let off: () => void;
beforeAll(() => {
  Object.defineProperty(HTMLElement.prototype, "scrollIntoView", { configurable: true, value: vi.fn() });
});
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
  useCommands.setState({ items: new Map() });
  useLayout.setState({ bottomOpen: true, bottomTab: "terminal", listCollapsed: false, listAutoCollapsed: false });
  off = registerBottomTab({ id: "terminal", label: "터미널", render: () => <input aria-label="하단 셸" /> });
});
afterEach(() => off());

function frame() {
  render(
    <Wired>
      <TooltipProvider>
        <SectionLayout
          list={
            <>
              <button type="button">첫 항목</button>
              <button type="button">둘째 항목</button>
            </>
          }
        >
          <Area kinds={fakeKinds} />
        </SectionLayout>
        <BottomPanel />
      </TooltipProvider>
    </Wired>,
  );
  act(() => void openTarget(run("A")));
}
const f6 = (init: KeyboardEventInit = {}) => fireEvent.keyDown(document.activeElement!, { code: "F6", ...init });
const button = (name: string) => screen.getByRole("button", { name });
const bottom = () => screen.getByRole("tab", { name: "터미널" });
const tab = () => document.querySelector<HTMLElement>("[data-tab-id]")!;

test("F6 goes from the list to the tabs, the pane, the bottom panel and back", () => {
  frame();
  act(() => button("둘째 항목").focus());
  f6();
  expect(tab()).toHaveFocus();
  f6();
  expect(section("run:A")).toHaveFocus();
  f6();
  expect(bottom()).toHaveFocus();
  f6();
  expect(button("둘째 항목")).toHaveFocus();
  f6({ shiftKey: true });
  expect(bottom()).toHaveFocus();
});

test("the list and the bottom panel take the focus back where it was", () => {
  frame();
  act(() => screen.getByRole("textbox", { name: "하단 셸" }).focus());
  act(() => button("첫 항목").focus());
  f6({ shiftKey: true });
  expect(screen.getByRole("textbox", { name: "하단 셸" })).toHaveFocus();
  f6();
  expect(button("첫 항목")).toHaveFocus();
});

test("a folded list, a closed panel and a row without tabs are passed over", () => {
  frame();
  act(() => useLayout.setState({ listCollapsed: true }));
  act(() => tab().focus());
  f6();
  expect(section("run:A")).toHaveFocus();
  f6();
  expect(bottom()).toHaveFocus();
  f6();
  expect(tab()).toHaveFocus();

  act(() => useLayout.setState({ bottomOpen: false, listCollapsed: false }));
  act(() => section("run:A")!.focus());
  f6();
  expect(button("첫 항목")).toHaveFocus();
});

test("without a tab only the list and the bottom panel are left", () => {
  render(
    <Wired>
      <TooltipProvider>
        <SectionLayout list={<button type="button">첫 항목</button>}>
          <Area kinds={fakeKinds} />
        </SectionLayout>
        <BottomPanel />
      </TooltipProvider>
    </Wired>,
  );
  f6();
  expect(button("첫 항목")).toHaveFocus();
  f6();
  expect(bottom()).toHaveFocus();
  f6();
  expect(button("첫 항목")).toHaveFocus();
});

test("an element that can no longer take the focus gives way to the first usable one of its area", () => {
  frame();
  act(() => button("둘째 항목").focus());
  f6();
  (button("둘째 항목") as HTMLButtonElement).disabled = true;
  f6({ shiftKey: true });
  expect(button("첫 항목")).toHaveFocus();
});
