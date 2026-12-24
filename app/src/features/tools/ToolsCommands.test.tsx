import { act, render, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { useCommands } from "../../shell/commands";
import { useToasts } from "../../ui";
import { findPane } from "../../workbench/layout";
import { useWorkbench } from "../../workbench/store";
import { prepareApiQuit } from "./api/quitGuard";
import { useApiTabs } from "./api/store";
import { ToolsCommands } from "./ToolsCommands";
import { resetTools } from "./test-tools";
import { useToolsView } from "./toolsView";
import { useTransformHandoff } from "./transforms/handoff";

beforeEach(resetTools);
const pane = () => findPane(useWorkbench.getState().layout, "page:tools");

it("registers clipboard command, reports failure safely and unregisters", async () => {
  const readText = vi.fn().mockRejectedValue(new Error("private diagnostic"));
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText } });
  const view = render(<ToolsCommands />);
  const command = useCommands.getState().items.get("tools.clipboard");
  expect(command?.label).toBe("클립보드로 변환…");
  await act(async () => command?.run());
  await waitFor(() => expect(useToasts.getState().items.at(-1)?.title).toContain("클립보드"));
  expect(JSON.stringify(useToasts.getState().items)).not.toContain("private diagnostic");
  expect(pane()).toBeUndefined();
  view.unmount();
  expect(useCommands.getState().items.has("tools.clipboard")).toBe(false);
});
it("uses clipboard only on command activation and ignores a read resolving after unmount", async () => {
  let resolve!: (text: string) => void;
  const readText = vi.fn(
    () =>
      new Promise<string>((done) => {
        resolve = done;
      }),
  );
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText } });
  const view = render(<ToolsCommands />);
  expect(readText).not.toHaveBeenCalled();
  act(() => useCommands.getState().items.get("tools.clipboard")?.run());
  await waitFor(() => expect(readText).toHaveBeenCalledOnce());
  view.unmount();
  await act(async () => resolve('{"private":1}'));
  expect(pane()).toBeUndefined();
  expect(useTransformHandoff.getState().pending).toBeNull();
});
it("reads clipboard on demand and hands the text to transforms without putting it in navigation", async () => {
  const readText = vi.fn().mockResolvedValue('{"clipboard":"fixture-value"}');
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText } });
  const view = render(<ToolsCommands />);
  expect(readText).not.toHaveBeenCalled();
  act(() => useCommands.getState().items.get("tools.clipboard")?.run());
  await waitFor(() => expect(useToolsView.getState().view).toEqual({ view: "transforms", tool: "json-format" }));
  expect(pane()).toBeDefined();
  expect(useTransformHandoff.getState().pending?.text).toBe('{"clipboard":"fixture-value"}');
  view.unmount();
});

it("a new request cannot navigate away from the current screen during native exit", () => {
  const view = render(<ToolsCommands />);
  const owner = new AbortController();
  try {
    act(() => {
      prepareApiQuit(owner.signal);
    });
    act(() => useCommands.getState().items.get("tools.api.new")?.run());
    expect(pane()).toBeUndefined();
    expect(useApiTabs.getState().tabs).toHaveLength(0);
    act(() => owner.abort());
    act(() => useCommands.getState().items.get("tools.api.new")?.run());
    expect(pane()).toBeDefined();
    expect(useApiTabs.getState().tabs).toHaveLength(1);
  } finally {
    view.unmount();
    owner.abort();
    useApiTabs.getState().reset();
  }
});
