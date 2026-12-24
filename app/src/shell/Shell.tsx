import { RouterProvider } from "@tanstack/react-router";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useLayoutEffect, useMemo, useState } from "react";
import { ActivityUplink } from "../features/activity/uplink";
import { AgentCommands } from "../features/agents/AgentCommands";
import { AgentDataProvider } from "../features/agents/AgentData";
import { NotesCommands } from "../features/notes/NotesCommands";
import { AttentionBridge } from "../features/notifications/AttentionBridge";
import { subscribeNativeNavigation } from "../features/notifications/native";
import { ProjectDataProvider } from "../features/projects/ProjectData";
import { ProjectSwitcher } from "../features/projects/ProjectSwitcher";
import { ProjectTitle } from "../features/projects/ProjectTitle";
import { WorkspaceOwner } from "../features/projects/workspace";
import { RunStopUndo } from "../features/runs/RunStopUndo";
import { SearchCommands } from "../features/search/SearchCommands";
import { registerSettingsNavigation, useSettingsUi } from "../features/settings/open";
import { restorePreferences } from "../features/settings/preferences";
import { SettingsCommands } from "../features/settings/SettingsCommands";
import { SourceCommands } from "../features/source/SourceCommands";
import { SourceSession } from "../features/source/session";
import { useShellPanes } from "../features/terminal/shellPanes";
import { TerminalCommands } from "../features/terminal/TerminalCommands";
import { ToolsCommands } from "../features/tools/ToolsCommands";
import { ToolsSession } from "../features/tools/ToolsSession";
import { useRpcSession } from "../rpc/RpcProvider";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { ToastHost } from "../ui/Toast";
import { followDocuments } from "../workbench/documents";
import { goSection } from "../workbench/history";
import { watchInput } from "../workbench/input";
import { applyLink, readLink } from "../workbench/links";
import { startWorkbench } from "../workbench/store";
import { useBottomTabs } from "./bottomTabs";
import { CommandPalette, type PaletteTrace } from "./CommandPalette";
import { Frame } from "./Frame";
import { bindProjectPanels, useLayout } from "./layout";
import { consumeNativeIntents, useNativeRuntime } from "./nativeRuntime";
import { forwardSelections, type MainNavigationPrompt, openMain, receiveMainNavigation } from "./openMain";
import { PAGES, POPOUTS, SettingsRoute } from "./pages";
import { buildRouter, protectPopoutHistory } from "./router";
import { useShellKeys } from "./useShellKeys";

// Browser popouts opened directly in a tab have no target name. Pin their initial kind too.
function windowLabel() {
  if ("__TAURI_INTERNALS__" in window) return getCurrentWindow().label;
  if (window.name.startsWith("popout-")) return window.name;
  return location.pathname.startsWith("/popout/") ? `popout-${location.pathname.split("/")[2]}-` : "main";
}

/** A component, so that only the main window keeps shell panes in step. */
function ShellPanes() {
  useShellPanes();
  return null;
}

export function Shell() {
  const [label] = useState(windowLabel);
  const ownsAttention = label === "main";
  const [palette, setPalette] = useState(false);
  useLayoutEffect(() => {
    if (ownsAttention) return bindProjectPanels();
  }, [ownsAttention]);
  useLayoutEffect(() => {
    if (ownsAttention) return watchInput(window);
  }, [ownsAttention]);
  const { client } = useRpcSession();
  useLayoutEffect(() => {
    if (ownsAttention) return followDocuments(client);
  }, [ownsAttention, client]);
  const [paletteTrace, setPaletteTrace] = useState<PaletteTrace>();
  const [projects, setProjects] = useState(false);
  const forward = ownsAttention ? undefined : openMain;
  const router = useMemo(() => {
    // Before the router: it reads which pane is active when it starts.
    if (ownsAttention) startWorkbench();
    return buildRouter({
      popoutLabel: ownsAttention ? undefined : label,
      frame: () => (
        <Frame project={<ProjectTitle onOpen={() => setProjects(true)} />} onOpenPalette={() => setPalette(true)} />
      ),
      pages: PAGES,
      settings: SettingsRoute,
      popouts: POPOUTS,
    });
  }, [ownsAttention, label]);
  const attentionLocation = useMemo(() => () => router.state.location, [router]);
  const showAgent = useMemo(
    () => (id?: string) => {
      if (forward) {
        if (id) forward({ agent: id });
        return;
      }
      void router.navigate({
        to: "/agents",
        search: (previous: Record<string, unknown>) => ({ ...previous, id, view: "list" }),
      });
    },
    [router, forward],
  );
  const [request, setRequest] = useState<MainNavigationPrompt>();
  useEffect(
    () => (ownsAttention ? receiveMainNavigation(showAgent, setRequest) : forwardSelections()),
    [ownsAttention, showAgent],
  );
  useLayoutEffect(() => {
    if (!ownsAttention) return protectPopoutHistory(router.history);
  }, [ownsAttention, router]);
  useEffect(() => {
    if (!ownsAttention) return;
    return subscribeNativeNavigation((target) => {
      const link = readLink(target.to, { ...target.search });
      return link ? applyLink(link, { outside: true }) : router.navigate(target);
    });
  }, [ownsAttention, router]);
  useEffect(() => {
    if (!ownsAttention || !("__TAURI_INTERNALS__" in window)) return;
    return consumeNativeIntents((intent) => {
      if (intent.kind === "palette") {
        setPaletteTrace(intent.traceId === undefined ? undefined : { id: intent.traceId, deferred: !!intent.deferred });
        setPalette(true);
        return;
      }
      const layout = useLayout.getState();
      if (intent.wasFocused && layout.bottomOpen && layout.bottomTab === "terminal") {
        void invoke("hide_main").catch(() => {});
        return;
      }
      useLayout.setState({ bottomOpen: true, bottomTab: "terminal", restoreBottom: false, bottomAutoCollapsed: false });
      useNativeRuntime.setState((state) => ({ bottomFocus: state.bottomFocus + 1 }));
    });
  }, [ownsAttention]);
  useEffect(
    () =>
      registerSettingsNavigation(() =>
        forward ? forward(`settings.tab.${useSettingsUi.getState().tab}`) : void router.navigate({ to: "/settings" }),
      ),
    [router, forward],
  );
  // Shells opened tabs of their own; without one the list of what did start is shown.
  const showLaunched = (result: { terminals: number; agents: number; services: number }) => {
    if (result.terminals > 0) return;
    if (result.agents > 0) void router.navigate({ to: "/agents" });
    else if (result.services > 0) goSection("/runs");
  };
  const showPalette = useMemo(() => () => (forward ? forward("palette") : setPalette(true)), [forward]);
  useEffect(() => restorePreferences(), []);
  useShellKeys({ label, router, forward, showPalette, openProjects: setProjects });
  useBottomTabs(router);
  const screens = <RouterProvider router={router} />;
  return (
    <ProjectDataProvider>
      <AgentDataProvider>
        {ownsAttention && <AttentionBridge location={attentionLocation} />}
        <ActivityUplink />
        <WorkspaceOwner value={ownsAttention}>
          {ownsAttention ? <ToolsSession>{screens}</ToolsSession> : screens}
        </WorkspaceOwner>
        <AgentCommands
          forward={forward}
          navigate={showAgent}
          currentId={() => {
            const search = router.state.location.search as Record<string, unknown>;
            return router.state.location.pathname === "/agents" && typeof search.id === "string"
              ? search.id
              : undefined;
          }}
        />
        <NotesCommands navigate={() => goSection("/notes")} />
        <SourceSession restore={ownsAttention} />
        <SourceCommands forward={forward} navigate={() => goSection("/source")} />
        <RunStopUndo />
        <ToastHost />
        {ownsAttention && (
          <>
            {request && (
              <ConfirmDialog
                open
                title={request.title}
                body={`[${request.label}] 요청을 수락하면 주 창에서 저장하지 않은 입력 내용이 사라질 수 있습니다.`}
                confirmLabel={request.confirmLabel}
                onConfirm={() => request.answer(true)}
                onCancel={() => request.answer(false)}
              />
            )}
            <ShellPanes />
            <TerminalCommands />
            <ToolsCommands />
            <SearchCommands navigate={() => void router.navigate({ to: "/search" })} />
            <SettingsCommands paletteOpen={palette} onLaunched={showLaunched} />
            <CommandPalette
              open={palette}
              trace={paletteTrace}
              onOpenChange={(open) => {
                setPalette(open);
                if (!open) setPaletteTrace(undefined);
              }}
            />
            <ProjectSwitcher open={projects} onOpenChange={setProjects} onLaunched={showLaunched} />
          </>
        )}
      </AgentDataProvider>
    </ProjectDataProvider>
  );
}
