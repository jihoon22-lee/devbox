import { Columns2, Rows2, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { useCommands } from "../../shell/commands";
import { type Binding, useKeymap } from "../../shell/keymap";
import { SectionLayout } from "../../shell/SectionLayout";
import { useStartSource } from "../../shell/startSource";
import { Button, EmptyState, IconButton, Tabs } from "../../ui";
import { scopeOf, useCurrentProject } from "../projects/store";
import { useTerminalFocus } from "./focus";
import { openNewTerminal, useNewTerminal } from "./newTerminal";
import { PaneTree } from "./PaneTree";
import { SessionList } from "./SessionList";
import {
  closePane,
  EMPTY_LAYOUT,
  moveToSplit,
  openTab,
  prune,
  scopeKey,
  sessionsIn,
  setRatio,
  titleOf,
  useTerminalLayout,
} from "./store";
import s from "./TerminalPage.module.css";
import { inScope, useSessions } from "./useSessions";

export function TerminalPage() {
  const scope = scopeOf(useCurrentProject());
  const project = scopeKey(scope);
  const sessions = useSessions();
  const layout = useTerminalLayout((state) => state.byProject[project] ?? EMPTY_LAYOUT);
  const update = useTerminalLayout((state) => state.update);
  const focusState = useTerminalFocus();
  const [focusRequest, setFocusRequest] = useState<{ session: string; version: number }>();
  const active = layout.tabs.find((tab) => tab.id === layout.active);
  const visible = active ? sessionsIn(active.root) : [];
  // Restored pane IDs are local preferences. Only attach after the complete list
  // confirms them. Keep the last confirmed panes mounted during a refresh.
  const attachable = visible.every((id) => sessions.items.some((item) => item.id === id && item.alive));
  const lastFocused = focusState.byProject[project];
  const focused = lastFocused && visible.includes(lastFocused) ? lastFocused : visible[0];
  useStartSource("page", attachable && focused ? { kind: "terminal", id: focused } : undefined);
  const creating = useNewTerminal((state) => state.busy);
  const pendingLaunches = useTerminalLayout((state) => state.pendingLaunches);
  // Every saved layout: one that is not on screen must not carry an ended shell back later.
  useEffect(() => {
    if (!sessions.data || sessions.isError || sessions.isFetching || creating) return;
    const state = useTerminalLayout.getState();
    if (state.pendingLaunches !== pendingLaunches) return;
    const listed = sessions.items.filter((session) => session.alive).map((session) => session.id);
    for (const key of Object.keys(state.byProject)) {
      const alive = new Set(listed);
      const latest = pendingLaunches[key];
      if (latest && BigInt(sessions.data.rev) < BigInt(latest.rev)) {
        for (const id of latest.ids) alive.add(id);
      } else {
        state.confirmLaunch(key, sessions.data.rev);
      }
      update(key, (current) => prune(current, alive));
    }
  }, [sessions.data, sessions.items, sessions.isError, sessions.isFetching, update, creating, pendingLaunches]);
  const split = (place: "row" | "column") => void openNewTerminal({ place, beside: focused });
  const closeFocused = () => {
    if (focused) update(project, (current) => closePane(current, focused));
  };
  const actions = useRef({ split, closeFocused });
  actions.current = { split, closeFocused };
  const bindings = useMemo<Binding[]>(
    () =>
      [
        { id: "term.splitRight", code: "KeyE", label: "오른쪽 분할", run: () => actions.current.split("row") },
        { id: "term.splitDown", code: "KeyD", label: "아래 분할", run: () => actions.current.split("column") },
        { id: "term.closePane", code: "KeyW", label: "칸 닫기", run: () => actions.current.closeFocused() },
      ].map((binding) => ({
        ...binding,
        ctrl: true,
        shift: true,
        scope: "section",
        enabled: () => {
          const element = document.activeElement;
          return (
            !!element?.closest('[data-keyscope="terminal"]') ||
            !element?.closest('input, textarea, select, [contenteditable="true"]')
          );
        },
      })),
    [],
  );
  useKeymap(bindings);
  const register = useCommands((state) => state.register);
  useEffect(() => {
    const cleanups = bindings.map((binding) =>
      register({
        id: binding.id,
        label: binding.label,
        keys: ["Ctrl", "Shift", binding.code.slice(3)],
        run: binding.run,
      }),
    );
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [bindings, register]);
  const onOpen = (id: string) => {
    update(project, (current) => openTab(current, id));
    focusState.focus(project, id);
    setFocusRequest((current) => ({ session: id, version: (current?.version ?? 0) + 1 }));
  };
  const onMoveToSplit = (id: string, dir: "row" | "column") => {
    if (!focused || focused === id) return;
    update(project, (current) => moveToSplit(current, id, focused, dir));
    focusState.focus(project, id);
    setFocusRequest((current) => ({ session: id, version: (current?.version ?? 0) + 1 }));
  };
  return (
    <SectionLayout
      list={
        <SessionList
          sessions={inScope(sessions.items, scope)}
          scope={scope}
          loading={!sessions.data && !sessions.isError}
          failed={sessions.isError}
          disabled={creating}
          focusedSession={focused}
          onRetry={() => void sessions.refetch()}
          onOpen={onOpen}
          onNew={(command, attachZellij, label) => openNewTerminal({ command, attachZellij, label })}
          onMoveToSplit={onMoveToSplit}
          onEnded={(id) => update(project, (current) => closePane(current, id))}
        />
      }
    >
      <div className={s.page} data-terminal-page="">
        {active ? (
          <>
            <Tabs
              items={layout.tabs.map((tab) => ({
                id: tab.id,
                label: titleOf(tab, sessions.items),
                closable: true,
                badge: sessionsIn(tab.root).some((id) => focusState.bells[id]) ? (
                  <span aria-label="터미널 벨"> ●</span>
                ) : undefined,
              }))}
              active={layout.active}
              onSelect={(id) => update(project, (current) => ({ ...current, active: id }))}
              onClose={(id) =>
                update(project, (current) => {
                  const tab = current.tabs.find((tab) => tab.id === id);
                  return tab ? sessionsIn(tab.root).reduce(closePane, current) : current;
                })
              }
              actions={
                <>
                  <IconButton
                    label="오른쪽 분할"
                    disabled={creating}
                    icon={<Columns2 size={16} />}
                    onClick={() => split("row")}
                  />
                  <IconButton
                    label="아래 분할"
                    disabled={creating}
                    icon={<Rows2 size={16} />}
                    onClick={() => split("column")}
                  />
                  <IconButton label="칸 닫기" icon={<X size={16} />} onClick={closeFocused} />
                </>
              }
            />
            <div className={s.body}>
              {attachable ? (
                <PaneTree
                  key={active.id}
                  pane={active.root}
                  focused={focused}
                  focusRequest={focusRequest}
                  onFocus={(id) => {
                    focusState.focus(project, id);
                    setFocusRequest((current) => (current && current.session !== id ? undefined : current));
                  }}
                  onCwd={focusState.setCwd}
                  onRatio={(path, ratio) => update(project, (current) => setRatio(current, active.id, path, ratio))}
                  onEnded={(id) => update(project, (current) => closePane(current, id))}
                />
              ) : (
                <EmptyState
                  title={sessions.isError ? "터미널 목록을 확인하지 못했습니다" : "저장된 터미널을 확인하는 중…"}
                />
              )}
            </div>
          </>
        ) : (
          <EmptyState
            title="열린 터미널이 없습니다"
            body="Ctrl+Shift+T로 새 터미널을 엽니다. 앱을 닫아도 터미널은 계속 실행됩니다."
            action={
              <Button variant="primary" disabled={creating} onClick={() => void openNewTerminal()}>
                새 터미널 열기
              </Button>
            }
          />
        )}
      </div>
    </SectionLayout>
  );
}
