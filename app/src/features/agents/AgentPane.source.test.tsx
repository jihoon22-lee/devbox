import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { act, render, screen, waitFor } from "@testing-library/react";
import { RpcError } from "../../rpc/client";
import { RpcProvider } from "../../rpc/RpcProvider";
import { activeSource } from "../../shell/startSource";
import { PaneContext } from "../../workbench/pane";
import { ProjectDataProvider } from "../projects/ProjectData";
import { ProjectWire } from "../projects/test-wire";
import { AgentDataProvider } from "./AgentData";
import { AgentPane } from "./AgentPane";
import { markDeleted, useDeleted } from "./history/deleted";
import { task } from "./test-fixtures";
import { useAgentsUi } from "./ui";

const detail = vi.hoisted(() => {
  let release!: () => void;
  const ready = new Promise<void>((resolve) => {
    release = resolve;
  });
  return { ready, release };
});
vi.mock(import("./detail/AgentDetail"), async (load) => {
  await detail.ready;
  return load();
});

test("the active task supplies the launch folder even while its detail is loading", async () => {
  const wire = new ProjectWire();
  let cache!: QueryClient;
  function CaptureCache() {
    cache = useQueryClient();
    return null;
  }
  const pane = (id?: string, active = true) => (
    <RpcProvider client={wire.client}>
      <CaptureCache />
      <ProjectDataProvider>
        <AgentDataProvider>
          <PaneContext.Provider value={{ active, holdsFocus: () => active }}>
            {id && <AgentPane id={id} />}
          </PaneContext.Provider>
        </AgentDataProvider>
      </ProjectDataProvider>
    </RpcProvider>
  );
  const view = render(pane());
  const original = useDeleted.getState();
  try {
    await waitFor(() => expect(wire.requests("agents.list")).toHaveLength(1));
    await act(async () =>
      wire.reply("agents.list", {
        rev: "1",
        items: [
          { ...task("one"), workdir: "/fixture/one" },
          { ...task("two"), workdir: "/fixture/two" },
          { ...task("gone", "closed", 2), closedHow: "merged" },
          task("discarded"),
        ],
      }),
    );
    view.rerender(pane("one"));
    expect(screen.getByText("에이전트 작업 상세 화면을 여는 중…")).toBeVisible();
    await waitFor(() => expect(activeSource()).toEqual({ kind: "folder", path: "/fixture/one" }));
    act(() => useAgentsUi.getState().setCreating(true));
    // Neither snapshot may restore a worktree that the other already saw removed.
    view.rerender(pane("discarded"));
    expect(activeSource()).toEqual({ kind: "folder", path: "/fixture/worktree" });
    act(() => {
      cache.setQueryData(["agents.get", { id: "discarded" }], {
        ...task("discarded", "closed", 2),
        closedHow: "discarded",
      });
    });
    expect(activeSource()).toBeUndefined();
    view.rerender(pane("gone"));
    expect(activeSource()).toBeUndefined();
    act(() => {
      cache.setQueryData(["agents.get", { id: "gone" }], task("gone"));
    });
    expect.soft(activeSource()).toBeUndefined();
    view.rerender(pane("two", false));
    expect(activeSource()).toBeUndefined();
    view.rerender(pane("two"));
    expect(activeSource()).toEqual({ kind: "folder", path: "/fixture/two" });
    expect(useAgentsUi.getState().source).toEqual({ kind: "folder", path: "/fixture/one" });

    const queryKey = ["agents.get", { id: "two" }];
    const latest = { ...task("two", "closed"), closedHow: "archived", workdir: "/fixture/updated" };
    act(() => {
      cache.setQueryData(queryKey, latest);
    });
    expect(activeSource()).toEqual({ kind: "folder", path: latest.workdir });
    expect(cache.getQueryCache().find({ queryKey })?.getObserversCount()).toBe(0);
    act(() => {
      cache.setQueryData(["agents.get", { id: "one" }], { ...task("one"), workdir: "/fixture/other" });
    });
    expect(activeSource()).toEqual({ kind: "folder", path: latest.workdir });
    for (const code of ["agents.not_found", "agents.task_deleted"] as const) {
      await act(async () => {
        await expect(
          cache.fetchQuery({ queryKey, staleTime: 0, retry: false, queryFn: () => Promise.reject(new RpcError(code)) }),
        ).rejects.toMatchObject({ code });
      });
      expect(activeSource()).toBeUndefined();
      act(() => {
        cache.setQueryData(queryKey, latest);
      });
      expect(activeSource()).toEqual({ kind: "folder", path: latest.workdir });
    }
    act(() => markDeleted(["two"]));
    expect(activeSource()).toBeUndefined();
    expect(wire.requests("agents.get")).toHaveLength(0);

    // The first real detail read creates a cache entry during render.
    const errors = vi.spyOn(console, "error");
    try {
      view.rerender(pane("uncached"));
      expect(cache.getQueryState(["agents.get", { id: "uncached" }])).toBeUndefined();
      await act(async () => {
        detail.release();
        await vi.dynamicImportSettled();
      });
      await waitFor(() => expect(wire.requests("agents.get")).toHaveLength(1));
      expect(wire.request("agents.get").params).toEqual({ id: "uncached" });
      expect(errors.mock.calls.filter(([line]) => String(line).includes("Cannot update a component"))).toEqual([]);
    } finally {
      errors.mockRestore();
    }
  } finally {
    view.unmount();
    useAgentsUi.getState().setCreating(false);
    useDeleted.setState(original, true);
    detail.release();
    await vi.dynamicImportSettled();
  }
});
