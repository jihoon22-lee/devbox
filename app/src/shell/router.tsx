import {
  createRootRoute,
  createRoute,
  createRouter,
  Link,
  Outlet,
  type RouterHistory,
  redirect,
  retainSearchParams,
  useRouterState,
} from "@tanstack/react-router";
import type { ReactNode } from "react";
import { startSection } from "../features/settings/preferences";
import { EmptyState } from "../ui";
import { bindHistory } from "../workbench/history";
import { SECTIONS } from "./sections";

const paths = new Set<string>(SECTIONS.map((section) => section.path));
const documentKind = (path: string) => /^\/popout\/(note|code)\/[^/]+\/?$/.exec(path)?.[1];

/** Keep the current close listener mounted. Only note links and document moves change a popout's path. */
export function protectPopoutHistory(history: RouterHistory) {
  const path = history.location.pathname;
  const kind = documentKind(path);
  return history.block({
    enableBeforeUnload: false,
    blockerFn: ({ nextLocation }) =>
      kind ? documentKind(nextLocation.pathname) !== kind : nextLocation.pathname !== path,
  });
}

export function lastSection(): string {
  try {
    const path = localStorage.getItem("devbox.lastSection");
    return path && paths.has(path) ? path : "/agents";
  } catch {
    return "/agents";
  }
}
/** The section whose list is shown, also while storage is blocked. */
let shown: string | undefined;
export function currentSection(): string {
  return shown ?? lastSection();
}
function remember(path: string) {
  shown = path;
  try {
    localStorage.setItem("devbox.lastSection", path);
  } catch {
    /* Storage may be unavailable in private browsing. */
  }
}
export interface RouterParts {
  popoutLabel?: string;
  frame: () => ReactNode;
  pages: Partial<
    Record<
      string,
      { component: () => ReactNode; validateSearch?: (search: Record<string, unknown>) => Record<string, unknown> }
    >
  >;
  popouts: { path: string; component: () => ReactNode }[];
}
function RouterFrame({ frame: FrameComponent }: { frame: () => ReactNode }) {
  const path = useRouterState({ select: (state) => state.location.pathname });
  return path.startsWith("/popout/") ? <Outlet /> : <FrameComponent />;
}
export function buildRouter(partsOrFrame: RouterParts | (() => ReactNode), history?: RouterHistory) {
  const parts: RouterParts =
    typeof partsOrFrame === "function" ? { frame: partsOrFrame, pages: {}, popouts: [] } : partsOrFrame;
  // A new router has shown no section yet.
  shown = undefined;
  const rootRoute = createRootRoute({
    component: parts.popoutLabel ? Outlet : () => <RouterFrame frame={parts.frame} />,
    validateSearch: (search: Record<string, unknown>): { gateway?: string; renderer?: "dom" } => ({
      ...(typeof search.gateway === "string" ? { gateway: search.gateway } : {}),
      ...(search.renderer === "dom" ? { renderer: "dom" as const } : {}),
    }),
    search: { middlewares: [retainSearchParams(["gateway", "renderer"])] },
    notFoundComponent: parts.popoutLabel
      ? () => <EmptyState title="이 화면은 주 창에서 열 수 있습니다" />
      : () => <EmptyState title="화면을 찾을 수 없습니다" action={<Link to="/agents">에이전트로 이동</Link>} />,
  });
  const index = createRoute({
    getParentRoute: () => rootRoute,
    path: "/",
    beforeLoad: ({ search }) => {
      const preference = startSection();
      throw redirect({ to: preference === "last" ? lastSection() : preference, search });
    },
  });
  const sectionRoutes = SECTIONS.map((section) =>
    createRoute({
      getParentRoute: () => rootRoute,
      path: section.path,
      onEnter: () => remember(section.path),
      validateSearch: parts.pages[section.path]?.validateSearch,
      component:
        parts.pages[section.path]?.component ??
        (() => <EmptyState title={section.label} body="이 화면은 다음 단계에서 제공됩니다." />),
    }),
  );
  // Panes, not sections: `readLink` opens them, and the list stays.
  const paneRoutes = ["/search", "/settings"].map((path) =>
    createRoute({
      getParentRoute: () => rootRoute,
      path,
      beforeLoad: ({ search: { gateway, renderer } }) => {
        throw redirect({ to: currentSection(), search: { gateway, renderer } });
      },
    }),
  );
  // A conditional around the entire child list drops the section search types from router inference.
  const mainRoutes = parts.popoutLabel ? [] : [index, ...sectionRoutes, ...paneRoutes];
  const popoutRoutes = parts.popouts
    .filter(({ path }) => !parts.popoutLabel || parts.popoutLabel.startsWith(`popout-${path.split("/")[2]}-`))
    .map((popout) => createRoute({ getParentRoute: () => rootRoute, path: popout.path, component: popout.component }));
  const router = createRouter({
    routeTree: rootRoute.addChildren([...mainRoutes, ...popoutRoutes]),
    history,
  });
  if (!parts.popoutLabel) bindHistory(router);
  return router;
}
