import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { RpcError } from "../../rpc/client";
import type { Methods } from "../../rpc/gen/rpc";
import { messageFor } from "../../rpc/messages";
import { useRpc } from "../../rpc/RpcProvider";
import { useCommands } from "../../shell/commands";
import { type Binding, useKeymap } from "../../shell/keymap";
import type { StartSource } from "../../shell/startSource";
import { useToasts } from "../../ui";
import { startedHere } from "../../workbench/input";
import { activePane, closePane } from "../../workbench/layout";
import { openTarget } from "../../workbench/open";
import { changeLayout, useWorkbench } from "../../workbench/store";
import { targetKey } from "../../workbench/target";
import { FolderDialog } from "../folders/FolderDialog";
import { scopeOf, useCurrentProject } from "../projects/store";
import { useCreateRecovery } from "./CreateRecovery";
import { pushCreateFailure } from "./createFailure";
import {
  absoluteFolder,
  chooseNewTerminalFolder,
  FolderProblem,
  handleNewTerminals,
  type NewTerminalRequest,
  openNewTerminal,
  sourceFor,
  useNewTerminal,
} from "./newTerminal";
import { openPopout } from "./popout";
import { type Session, useSessions } from "./useSessions";

type SessionList = Methods["terminal.list"]["result"];
/** What was decided when the user asked; it survives a detour through the folder dialog. */
interface Pressed {
  request: NewTerminalRequest;
  projectId: string | null;
  source: StartSource | null;
  /** Whether the user is still where they pressed: then the new shell takes the focus. */
  stayed: () => boolean;
  /** The `targetKey` of the pane a split goes beside. */
  beside?: string;
  /** The source shell's row, kept for its last folder: an ended shell loses `currentPath`. */
  from?: SessionList["items"][number];
}
interface Asking {
  version: number;
  title: string;
  initial: string;
  problem?: string;
  pressed: Pressed;
}
/** A profile or zellij shell that is watched for ending right after its start. */
interface Launch {
  id: string;
  name: string;
}

const START_WATCH_MS = 5000;

const activeKey = () => {
  const target = activePane(useWorkbench.getState().layout);
  return target && targetKey(target);
};
/** True until the user types, goes to another pane or has another one brought to the front. */
function watchUser(): () => boolean {
  const here = startedHere();
  const pane = activeKey();
  return () => here() && activeKey() === pane;
}

export function TerminalCommands() {
  const client = useRpc();
  const cache = useQueryClient();
  const { create, dialog } = useCreateRecovery();
  const [asking, setAsking] = useState<Asking>();
  const [launches, setLaunches] = useState<Launch[]>([]);
  const actions = useRef({ client, cache, create });
  actions.current = { client, cache, create };
  const submitRef = useRef<(pressed: Pressed, path: string) => Promise<string | undefined>>(async () => undefined);
  const register = useCommands((state) => state.register);
  useEffect(() => {
    let versions = 0;
    const list = () => actions.current.cache.getQueryData<SessionList>(["terminal.list", { projectId: null }]);
    const capture = (request: NewTerminalRequest): Pressed => {
      const scope = scopeOf(useCurrentProject.getState()),
        source = sourceFor(request);
      return {
        request,
        source,
        stayed: watchUser(),
        beside: request.beside ?? activeKey(),
        projectId: request.at !== "home" && scope.kind === "project" ? scope.id : null,
        from: source?.kind === "terminal" ? list()?.items.find((item) => item.id === source.id) : undefined,
      };
    };
    const attempt = async ({ request, projectId, source, stayed, beside }: Pressed, beforePlacing?: () => void) => {
      const { client, create } = actions.current;
      const cwd =
        source?.kind === "terminal"
          ? (await client.call("terminal.current_directory", { id: source.id })).path
          : source
            ? await absoluteFolder(client, source.path)
            : null;
      const session = await create({
        projectId,
        cwd,
        title: null,
        command: request.command ?? null,
        attachZellij: request.attachZellij ?? null,
      });
      beforePlacing?.();
      // A pane to split that is gone by now gives a new tab.
      openTarget(
        { kind: "terminal", id: session.id },
        { place: request.place, beside, show: stayed() ? "focus" : "behind" },
      );
      const name = request.label ?? request.attachZellij ?? request.command;
      if (name !== undefined) setLaunches((current) => [...current, { id: session.id, name }]);
    };
    const askAgain = (pressed: Pressed, error: unknown) => {
      if (!(error instanceof FolderProblem) && !isFolderError(error)) return false;
      const detail = error instanceof RpcError ? (error.detail as { path?: string } | undefined) : undefined;
      const from = pressed.from,
        known = from && (from.currentPath ?? from.cwd);
      // An ended shell names no path; a folder tmux could not tell is empty.
      const path =
        error instanceof FolderProblem
          ? pressed.source?.kind === "folder"
            ? pressed.source.path
            : undefined
          : error instanceof RpcError && error.code === "terminal.not_found"
            ? known
            : detail?.path;
      const reason = error instanceof RpcError ? messageFor(error.code, error.detail).title : error.message;
      setAsking({
        version: ++versions,
        title: "폴더 다시 선택",
        initial: path || from?.cwd || "~",
        problem: path ? `${reason} 마지막 경로: ${path}` : reason,
        pressed,
      });
      return true;
    };
    const run = async (pressed: Pressed) => {
      useNewTerminal.setState({ busy: true });
      try {
        await attempt(pressed);
        return true;
      } catch (error) {
        if (!askAgain(pressed, error)) pushCreateFailure(error);
        return false;
      } finally {
        useNewTerminal.setState({ busy: false });
      }
    };
    submitRef.current = async (pressed, path) => {
      if (useNewTerminal.getState().busy) return;
      useNewTerminal.setState({ busy: true });
      try {
        // Close before the pane appears, or the dialog keeps the focus away from it.
        // The press on the dialog's button is what the new shell answers.
        const again = { ...pressed, source: { kind: "folder" as const, path }, stayed: watchUser() };
        await attempt(again, () => setAsking(undefined));
      } catch (error) {
        if (error instanceof FolderProblem) return error.message;
        if (isFolderError(error)) return messageFor(error.code, error.detail).title;
        pushCreateFailure(error);
      } finally {
        useNewTerminal.setState({ busy: false });
      }
    };
    const stop = handleNewTerminals({
      open: (request) => (useNewTerminal.getState().busy ? Promise.resolve(false) : run(capture(request))),
      choose: (request) => {
        if (useNewTerminal.getState().busy) return;
        const pressed = capture({ ...request, at: "auto" });
        const { source, from } = pressed;
        setAsking({
          version: ++versions,
          title: "폴더 선택",
          initial: (source?.kind === "folder" ? source.path : from && (from.currentPath ?? from.cwd)) || "~",
          pressed,
        });
      },
    });
    const cleanups = [
      stop,
      register({
        id: "term.new",
        label: "새 터미널",
        keys: ["Ctrl", "Shift", "T"],
        pane: true,
        run: () => void openNewTerminal(),
      }),
      register({ id: "term.newHome", label: "홈에서 새 터미널", run: () => void openNewTerminal({ at: "home" }) }),
      register({ id: "term.newFolder", label: "폴더를 골라 새 터미널", run: () => chooseNewTerminalFolder() }),
      register({
        id: "term.popout",
        label: "터미널을 새 창으로",
        pane: true,
        run: () => {
          const target = activePane(useWorkbench.getState().layout);
          if (target?.kind !== "terminal") {
            useToasts.getState().push({ tone: "info", title: "먼저 터미널을 여세요" });
            return;
          }
          void openPopout("terminal", target.id).catch(() =>
            useToasts.getState().push({ tone: "danger", title: "새 창을 열지 못했습니다" }),
          );
        },
      }),
    ];
    return () => {
      cleanups.forEach((cleanup) => cleanup());
      useNewTerminal.setState({ busy: false });
    };
  }, [register]);
  const bindings = useMemo<Binding[]>(
    () => [
      {
        id: "term.new",
        code: "KeyT",
        ctrl: true,
        shift: true,
        scope: "app",
        label: "새 터미널",
        run: () => void openNewTerminal(),
      },
    ],
    [],
  );
  useKeymap(bindings);
  return (
    <>
      {asking && (
        <FolderDialog
          key={asking.version}
          title={asking.title}
          confirmLabel="새 터미널 열기"
          initial={asking.initial}
          problem={asking.problem}
          onSubmit={(path) => submitRef.current(asking.pressed, path)}
          onClose={() => setAsking(undefined)}
        />
      )}
      {dialog}
      {launches.map((launch) => (
        <LaunchWatch
          key={launch.id}
          launch={launch}
          onDone={() => setLaunches((current) => current.filter((item) => item.id !== launch.id))}
        />
      ))}
    </>
  );
}

/** `not_found` is only answered by the folder lookup: the source shell ended. */
function isFolderError(error: unknown): error is RpcError {
  return error instanceof RpcError && (error.code === "terminal.cwd_invalid" || error.code === "terminal.not_found");
}

function LaunchWatch({ launch, onDone }: { launch: Launch; onDone: () => void }) {
  const list = useSessions();
  const latest = useRef({ refetch: list.refetch, onDone });
  latest.current = { refetch: list.refetch, onDone };
  const reported = useRef(false);
  // Only a row that says so: a row that is gone was closed by the user or by the app.
  const report = useCallback(
    (items: Session[]) => {
      if (reported.current || items.find((item) => item.id === launch.id)?.alive !== false) return false;
      reported.current = true;
      useToasts.getState().push({ tone: "danger", title: "시작하자마자 끝났습니다", body: launch.name });
      changeLayout((layout) => closePane(layout, targetKey({ kind: "terminal", id: launch.id })));
      return true;
    },
    [launch],
  );
  useEffect(() => {
    if (report(list.items)) latest.current.onDone();
  }, [report, list.items]);
  useEffect(() => {
    // A shell that exits by itself publishes nothing, so the last poll may be seconds old.
    const timer = setTimeout(async () => {
      const read = await latest.current.refetch();
      if (!read.isError) report(read.data?.items ?? []);
      latest.current.onDone();
    }, START_WATCH_MS);
    return () => clearTimeout(timer);
  }, [report]);
  return null;
}
