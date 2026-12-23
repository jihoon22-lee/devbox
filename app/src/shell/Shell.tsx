import { RouterProvider } from "@tanstack/react-router";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useLayoutEffect, useMemo, useState } from "react";
import { ActivityUplink } from "../features/activity/uplink";
import { AgentCommands } from "../features/agents/AgentCommands";
import { AgentDataProvider } from "../features/agents/AgentData";
import { PopoutAgentGrid } from "../features/agents/AgentGrid";
import { AgentsPage, agentsSearch } from "../features/agents/AgentsPage";
import { PopoutAgent } from "../features/agents/detail/AgentDetail";
import { CaptureWindow } from "../features/capture/CaptureWindow";
import { NotesCommands } from "../features/notes/NotesCommands";
import { NotesRoute, notesSearch } from "../features/notes/NotesPage";
import { PopoutNote } from "../features/notes/PopoutNote";
import { AttentionBridge } from "../features/notifications/AttentionBridge";
import { subscribeNativeNavigation } from "../features/notifications/native";
import { ProblemsPanel } from "../features/problems/ProblemsPanel";
import { ProjectDataProvider } from "../features/projects/ProjectData";
import { ProjectSwitcher } from "../features/projects/ProjectSwitcher";
import { ProjectTitle } from "../features/projects/ProjectTitle";
import { WorkspaceOwner } from "../features/projects/workspace";
import { BottomLogs } from "../features/runs/BottomLogs";
import { RunStopUndo } from "../features/runs/RunStopUndo";
import { RunsPage } from "../features/runs/RunsPage";
import { runsSearch } from "../features/runs/search";
import { SearchCommands } from "../features/search/SearchCommands";
import { SearchRoute } from "../features/search/SearchPage";
import { openSettings, registerSettingsNavigation, useSettingsUi } from "../features/settings/open";
import { restorePreferences } from "../features/settings/preferences";
import { SettingsCommands } from "../features/settings/SettingsCommands";
import { SettingsRoute } from "../features/settings/SettingsPage";
import { sourceSearch } from "../features/source/editor/location";
import { PopoutCode } from "../features/source/PopoutCode";
import { SourceCommands } from "../features/source/SourceCommands";
import { SourceRoute } from "../features/source/SourcePage";
import { SourceSession } from "../features/source/session";
import { BottomTerminal } from "../features/terminal/BottomTerminal";
import { PopoutTerminal } from "../features/terminal/PopoutTerminal";
import { TerminalCommands } from "../features/terminal/TerminalCommands";
import { TerminalPage } from "../features/terminal/TerminalPage";
import { toolsSearch } from "../features/tools/search";
import { ToolsCommands } from "../features/tools/ToolsCommands";
import { ToolsPage } from "../features/tools/ToolsPage";
import { ConfirmDialog } from "../ui/ConfirmDialog";
import { ToastHost } from "../ui/Toast";
import { registerBottomTab } from "./BottomPanel";
import { CommandPalette, type PaletteTrace } from "./CommandPalette";
import { useCommands } from "./commands";
import { Frame } from "./Frame";
import { type Binding, useKeymap } from "./keymap";
import { bindProjectPanels, useLayout } from "./layout";
import { consumeNativeIntents, useNativeRuntime } from "./nativeRuntime";
import { forwardSelections, type MainNavigationPrompt, openMain, receiveMainNavigation } from "./openMain";
import { buildRouter, protectPopoutHistory } from "./router";
import { SECTIONS } from "./sections";
import { uiBindings } from "./uiShortcuts";

// Browser popouts opened directly in a tab have no target name. Pin their initial kind too.
function windowLabel() {
  if ("__TAURI_INTERNALS__" in window) return getCurrentWindow().label;
  if (window.name.startsWith("popout-")) return window.name;
  return location.pathname.startsWith("/popout/") ? `popout-${location.pathname.split("/")[2]}-` : "main";
}

export function Shell() {
  const [label] = useState(windowLabel);
  const ownsAttention = label === "main";
  const [palette, setPalette] = useState(false);
  useLayoutEffect(() => {
    if (ownsAttention) return bindProjectPanels();
  }, [ownsAttention]);
  const [paletteTrace, setPaletteTrace] = useState<PaletteTrace>();
  const [projects, setProjects] = useState(false);
  const forward = ownsAttention ? undefined : openMain;
  const router = useMemo(
    () =>
      buildRouter({
        popoutLabel: ownsAttention ? undefined : label,
        frame: () => (
          <Frame project={<ProjectTitle onOpen={() => setProjects(true)} />} onOpenPalette={() => setPalette(true)} />
        ),
        pages: {
          "/source": { component: SourceRoute, validateSearch: sourceSearch },
          "/terminal": { component: TerminalPage },
          "/runs": { component: RunsPage, validateSearch: runsSearch },
          "/agents": { component: AgentsPage, validateSearch: agentsSearch },
          "/tools": { component: ToolsPage, validateSearch: toolsSearch },
          "/search": { component: SearchRoute },
          "/notes": { component: NotesRoute, validateSearch: notesSearch },
        },
        settings: SettingsRoute,
        popouts: [
          { path: "/popout/terminal/$id", component: PopoutTerminal },
          { path: "/popout/agent/$id", component: PopoutAgent },
          { path: "/popout/agents-grid", component: PopoutAgentGrid },
          { path: "/popout/note/$key", component: PopoutNote },
          { path: "/popout/capture", component: CaptureWindow },
          { path: "/popout/code/$key", component: PopoutCode },
        ],
      }),
    [ownsAttention, label],
  );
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
    if (ownsAttention) return subscribeNativeNavigation((target) => router.navigate(target));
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
  const showPalette = useMemo(() => () => (forward ? forward("palette") : setPalette(true)), [forward]);
  const bindings = useMemo<Binding[]>(
    () => [
      ...uiBindings(),
      ...SECTIONS.map((section) => ({
        id: `go.${section.path}`,
        code: `Digit${section.digit}`,
        ctrl: true,
        scope: "app" as const,
        label: `${section.label} 열기`,
        run: () => (forward ? forward(`go.${section.path}`) : void router.navigate({ to: section.path })),
      })),
      {
        id: "palette",
        code: "KeyP",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "명령 팔레트",
        run: showPalette,
      },
      {
        id: "projects.open",
        code: "KeyO",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "프로젝트 전환",
        run: () => (forward ? forward("projects.open") : setProjects(true)),
      },
      { id: "palette.f1", code: "F1", scope: "app", label: "명령 팔레트", run: showPalette },
      { id: "palette.k", code: "KeyK", ctrl: true, scope: "app", label: "명령 팔레트", run: showPalette },
      { id: "nav.back", code: "ArrowLeft", alt: true, scope: "app", label: "뒤로", run: () => router.history.back() },
      {
        id: "nav.forward",
        code: "ArrowRight",
        alt: true,
        scope: "app",
        label: "앞으로",
        run: () => router.history.forward(),
      },
    ],
    [router, forward, showPalette],
  );
  useKeymap(bindings);
  useEffect(() => registerBottomTab({ id: "terminal", label: "터미널", render: () => <BottomTerminal /> }), []);
  useEffect(
    () =>
      registerBottomTab({
        id: "logs",
        label: "로그",
        render: () => (
          <BottomLogs
            onOpenCode={(key, location) => void router.navigate({ to: "/source", search: { ...key, ...location } })}
          />
        ),
      }),
    [router],
  );
  useEffect(
    () =>
      registerBottomTab({
        id: "problems",
        label: "문제",
        render: () => (
          <ProblemsPanel
            onOpenCode={(key, location) => void router.navigate({ to: "/source", search: { ...key, ...location } })}
          />
        ),
      }),
    [router],
  );
  useEffect(() => {
    const cleanupPreferences = restorePreferences();
    const onMouse = (event: MouseEvent) => {
      if (
        event.defaultPrevented ||
        document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]')
      )
        return;
      if (event.button !== 3 && event.button !== 4) return;
      event.preventDefault();
      if (event.button === 3) router.history.back();
      else router.history.forward();
    };
    window.addEventListener("mouseup", onMouse);
    return () => {
      window.removeEventListener("mouseup", onMouse);
      cleanupPreferences();
    };
  }, [router]);
  const register = useCommands((state) => state.register);
  useEffect(() => {
    const cleanups = bindings
      .filter((binding) => !binding.id.startsWith("palette."))
      .map((binding) =>
        register({
          id: binding.id,
          label: binding.label,
          keys: [
            ...(binding.ctrl ? ["Ctrl"] : []),
            ...(binding.shift ? ["Shift"] : []),
            ...(binding.alt ? ["Alt"] : []),
            ({ Backquote: "`", Equal: "=", Minus: "-" } as Record<string, string>)[binding.code] ??
              binding.code.replace(/^(Key|Digit)/, ""),
          ],
          run: binding.run,
        }),
      );
    cleanups.push(register({ id: "settings.open", label: "설정 열기", run: () => openSettings("general") }));
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [bindings, register]);
  return (
    <ProjectDataProvider>
      <AgentDataProvider>
        {ownsAttention && <AttentionBridge location={attentionLocation} />}
        <ActivityUplink />
        <WorkspaceOwner value={ownsAttention}>
          <RouterProvider router={router} />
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
        <NotesCommands navigate={() => void router.navigate({ to: "/notes" })} />
        <SourceSession restore={ownsAttention} />
        <SourceCommands forward={forward} navigate={() => void router.navigate({ to: "/source" })} />
        <RunStopUndo />
        <ToastHost />
        {ownsAttention && (
          <>
            {request && (
              <ConfirmDialog
                open
                title={request.selection ? "분리 창에서 선택한 내용을 열까요?" : "분리 창에서 요청한 화면을 열까요?"}
                body={`[${request.label}] 요청을 수락하면 주 창에서 저장하지 않은 입력 내용이 사라질 수 있습니다.`}
                confirmLabel={request.selection ? "변환 도구에서 열기" : "화면 열기"}
                onConfirm={() => request.answer(true)}
                onCancel={() => request.answer(false)}
              />
            )}
            <TerminalCommands navigate={() => void router.navigate({ to: "/terminal" })} />
            <ToolsCommands navigate={(search) => router.navigate({ to: "/tools", search })} />
            <SearchCommands navigate={() => void router.navigate({ to: "/search" })} />
            <SettingsCommands
              paletteOpen={palette}
              onLaunched={(result) => {
                if (result.terminals > 0) void router.navigate({ to: "/terminal" });
                else if (result.agents > 0) void router.navigate({ to: "/agents" });
                else if (result.services > 0) void router.navigate({ to: "/runs" });
              }}
            />
            <CommandPalette
              open={palette}
              trace={paletteTrace}
              onOpenChange={(open) => {
                setPalette(open);
                if (!open) setPaletteTrace(undefined);
              }}
            />
            <ProjectSwitcher
              open={projects}
              onOpenChange={setProjects}
              onLaunched={() => void router.navigate({ to: "/terminal" })}
            />
          </>
        )}
      </AgentDataProvider>
    </ProjectDataProvider>
  );
}
