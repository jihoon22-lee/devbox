import { act, render, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { ProjectWire } from "../features/projects/test-wire";
import { useTransformHandoff } from "../features/tools/transforms/handoff";
import { RpcProvider } from "../rpc/RpcProvider";
import { TooltipProvider, useToasts } from "../ui";
import { openTarget } from "../workbench/open";
import { resetWorkbench } from "../workbench/store";
import { useCommands } from "./commands";
import { useLayout } from "./layout";
import { Shell } from "./Shell";

vi.mock("../features/terminal/TerminalView", () => ({ TerminalView: () => <div /> }));
beforeEach(() => {
  resetWorkbench();
  localStorage.clear();
});
it("Shell drops the sent text with a fixed toast when the tools pane cannot open", async () => {
  window.history.replaceState({}, "", "/notes");
  vi.spyOn(window, "scrollTo").mockImplementation(() => {});
  useLayout.setState({ bottomOpen: false });
  useToasts.setState({ items: [] });
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { readText: vi.fn().mockResolvedValue('{"private":"fixture"}') },
  });
  const wire = new ProjectWire({ trustNotRequired: true });
  const view = render(
    <RpcProvider client={wire.client}>
      <TooltipProvider>
        <Shell />
      </TooltipProvider>
    </RpcProvider>,
  );
  await waitFor(() => expect(useCommands.getState().items.has("tools.clipboard")).toBe(true));
  act(() => {
    for (let index = 0; index < 64; index++) openTarget({ kind: "terminal", id: `full-${index}` });
  });
  act(() => useCommands.getState().items.get("tools.clipboard")?.run());
  await waitFor(() =>
    expect(useToasts.getState().items.some((item) => item.title === "변환 도구를 열지 못했습니다.")).toBe(true),
  );
  expect(useTransformHandoff.getState().pending).toBeNull();
  expect(JSON.stringify(useToasts.getState().items)).not.toContain("fixture");
  view.unmount();
  window.history.replaceState({}, "", "/");
});
