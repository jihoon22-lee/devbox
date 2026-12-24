import { createMemoryHistory, Outlet, RouterProvider } from "@tanstack/react-router";
import { type RenderResult, render } from "@testing-library/react";
import { type ReactNode, useEffect } from "react";
import { AgentDataProvider } from "../features/agents/AgentData";
import { runsSearch } from "../features/runs/search";
import type { RpcClient } from "../rpc/client";
import { RpcProvider } from "../rpc/RpcProvider";
import { buildRouter } from "../shell/router";
import { SectionLayout } from "../shell/SectionLayout";
import { ToastHost, TooltipProvider } from "../ui";
import { Area } from "./Area";
import { watchInput } from "./input";
import type { Layout } from "./layout";
import { resetWorkbench } from "./store";

type Router = ReturnType<typeof buildRouter>;

/** A list beside the `Area` in the app's router and an `RpcProvider`. Shared by the sections that move here. */
export function renderSection(
  list: ReactNode,
  {
    client,
    path = "/runs",
    layout,
    around = (tree) => tree,
  }: { client: RpcClient; path?: string; layout?: Layout; around?: (tree: ReactNode) => ReactNode },
): RenderResult & { router: Router } {
  window.scrollTo = () => {};
  if (layout) resetWorkbench(layout);
  function Frame() {
    useEffect(() => watchInput(window), []);
    return (
      <>
        <SectionLayout list={<Outlet />}>
          <Area />
        </SectionLayout>
        <ToastHost />
      </>
    );
  }
  const section = `/${path.split(/[/?]/)[1]}`;
  const router = buildRouter(
    {
      frame: Frame,
      pages: { [section]: { component: () => <>{list}</>, validateSearch: runsSearch } },
      settings: () => null,
      popouts: [],
    },
    createMemoryHistory({ initialEntries: [path] }),
  );
  const view = render(
    <RpcProvider client={client}>
      {/* The tasks sit above the body as in the app: a run's pane offers them. */}
      <AgentDataProvider>
        <TooltipProvider>{around(<RouterProvider router={router} />)}</TooltipProvider>
      </AgentDataProvider>
    </RpcProvider>,
  );
  return { ...view, router };
}
