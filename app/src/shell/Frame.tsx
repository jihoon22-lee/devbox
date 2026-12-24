import { Outlet, useRouter, useRouterState } from "@tanstack/react-router";
import { type ReactNode, useRef } from "react";
import { Area } from "../workbench/Area";
import { goSection } from "../workbench/history";
import { ActivityBar } from "./ActivityBar";
import { BottomPanel } from "./BottomPanel";
import { ConnectionBanner } from "./ConnectionBanner";
import s from "./Frame.module.css";
import { SectionBoundary } from "./SectionBoundary";
import { SectionLayout } from "./SectionLayout";
import { StartupProblems } from "./StartupProblems";
import { StatusBar } from "./StatusBar";
import { useStartArea } from "./startSource";
import { TitleBar } from "./TitleBar";
import { useAutoCollapse } from "./useAutoCollapse";
export function Frame({ project, onOpenPalette }: { project: ReactNode; onOpenPalette: () => void }) {
  const path = useRouterState({ select: (state) => state.matches.at(-1)?.pathname ?? state.location.pathname });
  const router = useRouter();
  const frame = useRef<HTMLDivElement>(null);
  useAutoCollapse(frame);
  useStartArea(path.split("/")[1] ?? "");
  return (
    <div ref={frame} className={s.frame}>
      <div className={s.title}>
        <TitleBar project={project} onOpenPalette={onOpenPalette} />
      </div>
      <div className={s.activity}>
        <ActivityBar />
      </div>
      <main className={s.main} tabIndex={-1}>
        <ConnectionBanner />
        <StartupProblems />
        {/* Focusable, so a click on plain page text stays on the page instead of reaching <main>. */}
        <div className={s.content} data-start-area="page" tabIndex={-1}>
          <SectionLayout
            list={
              <SectionBoundary
                resetKey={path}
                onNavigate={() => goSection(path === "/agents" ? "/terminal" : "/agents", router)}
              >
                <Outlet />
              </SectionBoundary>
            }
          >
            <Area />
          </SectionLayout>
        </div>
        <BottomPanel />
      </main>
      <div className={s.status}>
        <StatusBar />
      </div>
    </div>
  );
}
