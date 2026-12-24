import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { RpcError } from "../../rpc/client";
import { messageText } from "../../rpc/messages";
import { useRpcMutation, useRpcQuery } from "../../rpc/query";
import { useCommands } from "../../shell/commands";
import { useToasts } from "../../ui";
import { startedHere } from "../../workbench/input";
import { isRegisteredProject, useProjectData } from "../projects/ProjectData";
import { useCurrentProject } from "../projects/store";
import { useProjectTrust } from "../projects/useProjectTrust";
import { openLaunched } from "../terminal/shellPanes";
import { openSettings, type SettingsTab } from "./open";

const SETTINGS_TAB_COMMANDS: readonly { id: SettingsTab; label: string }[] = [
  { id: "general", label: "설정: 일반" },
  { id: "notes", label: "설정: 노트" },
  { id: "activity", label: "설정: 활동" },
  { id: "agents", label: "설정: 에이전트" },
  { id: "secrets", label: "설정: 비밀" },
  { id: "shortcuts", label: "설정: 단축키" },
  { id: "diagnostics", label: "설정: 앱 진단" },
  { id: "performance", label: "설정: 성능" },
  { id: "about", label: "설정: 정보" },
];

export function SettingsCommands({
  paletteOpen,
  onLaunched,
}: {
  paletteOpen: boolean;
  onLaunched: (result: { terminals: number; agents: number; services: number }) => void;
}) {
  const register = useCommands((state) => state.register);
  const projectId = useCurrentProject((state) => state.id);
  const projects = useProjectData();
  const project = projects.data?.items.find((item) => item.id === projectId);
  const config = useRpcQuery(
    "projects.config",
    { id: projectId ?? "" },
    { enabled: Boolean(projectId && paletteOpen) },
  );
  const launch = useRpcMutation("projects.launch");
  const qc = useQueryClient();
  const trust = useProjectTrust(`palette-launch:${projectId ?? ""}`);
  const launching = useRef(false);
  const mounted = useRef(true);
  const runRef = useRef<(targetId: string) => Promise<void>>(async () => {});

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    if (trust.notice) {
      useToasts.getState().push({ tone: "warn", title: trust.notice });
    }
  }, [trust.notice]);

  runRef.current = async (targetId: string) => {
    if (!targetId || launching.current) return;
    launching.current = true;
    const here = startedHere();
    try {
      const ok = await trust.ensure({
        id: targetId,
        operation: "launch",
        agentId: null,
        worktrees: [],
        worktree: null,
      });
      if (!ok || !mounted.current || useCurrentProject.getState().id !== targetId || !isRegisteredProject(qc, targetId))
        return;
      const result = await launch.mutateAsync({ id: targetId });
      if (!mounted.current) return;
      openLaunched(result.terminalIds, result.rev, here() ? "focus" : "behind");
      useToasts.getState().push({
        tone: "ok",
        title: `터미널 ${result.terminals}개 · 에이전트 ${result.agents}개 · 서비스 ${result.services}개를 시작했습니다`,
      });
      void qc.invalidateQueries({ queryKey: ["terminal.list"] });
      void qc.invalidateQueries({ queryKey: ["agents.list"] });
      void qc.invalidateQueries({ queryKey: ["projects.summary"] });
      if (useCurrentProject.getState().id === targetId) onLaunched(result);
    } catch (error) {
      if (!mounted.current) return;
      const e = error instanceof RpcError ? error : new RpcError("internal");
      useToasts.getState().push({
        tone: "danger",
        title: "시작 구성을 실행하지 못했습니다",
        body: messageText(e.code, e.detail, e.diagnosticId),
      });
    } finally {
      launching.current = false;
    }
  };

  useEffect(() => {
    const cleanups = SETTINGS_TAB_COMMANDS.map((tab) =>
      register({ id: `settings.tab.${tab.id}`, label: tab.label, run: () => openSettings(tab.id) }),
    );
    return () => cleanups.forEach((cleanup) => cleanup());
  }, [register]);

  const cfg = config.data?.config.launch;
  const hasLaunch =
    Boolean(project && config.data && !config.data.error && cfg) &&
    ((cfg?.services.length ?? 0) > 0 || (cfg?.terminals.length ?? 0) > 0 || (cfg?.agents.length ?? 0) > 0);
  const targetId = project?.id;
  const targetName = project?.name;
  useEffect(() => {
    if (!hasLaunch || !targetId) return;
    return register({
      id: "projects.launch",
      targetId,
      label: `시작 구성 실행 · ${targetName}`,
      run: () => void runRef.current(targetId),
    });
  }, [hasLaunch, targetId, targetName, register]);

  return trust.dialog;
}
