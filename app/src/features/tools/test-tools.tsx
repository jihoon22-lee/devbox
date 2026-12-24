/** The tools list beside the body with the tools pane, for tests. */
import { act } from "@testing-library/react";
import { vi } from "vitest";
import type { RpcClient } from "../../rpc/client";
import { resetWorkbench } from "../../workbench/store";
import { renderSection } from "../../workbench/test-area";
import { ProjectWire } from "../projects/test-wire";
import { ApiBackendProvider } from "./api/backend";
import { FakeBackend } from "./api/test-backend";
import type { ToolsSearch } from "./search";
import { ToolsRoute } from "./ToolsRoute";
import { openTools, useToolsView } from "./toolsView";

export function resetTools(): void {
  resetWorkbench();
  localStorage.clear();
  useToolsView.setState({ view: {}, path: undefined });
}

export function renderTools({
  backend = new FakeBackend(),
  client = new ProjectWire().client,
}: {
  backend?: FakeBackend;
  client?: RpcClient;
} = {}) {
  return renderSection(<ToolsRoute />, {
    client,
    path: "/tools",
    around: (tree) => <ApiBackendProvider backend={backend}>{tree}</ApiBackendProvider>,
  });
}

/** As a button of the list does it: the pane shows `search`. */
export const showTools = (search: ToolsSearch) => act(() => void openTools(search, { show: "visible" }));

/** jsdom has no layout: every element reports `width` until `resize` changes it and tells the observers. */
export function stubWidth(width: number) {
  const observers = new Set<() => void>();
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(() => width);
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly tell: () => void) {}
      observe() {
        observers.add(this.tell);
      }
      unobserve() {}
      disconnect() {
        observers.delete(this.tell);
      }
    },
  );
  return {
    resize(next: number) {
      width = next;
      act(() => {
        for (const tell of observers) tell();
      });
    },
  };
}
