import { useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { confirmPolicy, useRpcMutation, useRpcQuery } from "../../rpc/query";
import { Button, ConfirmDialog, EmptyState, ErrorState } from "../../ui";
import { useOptionalProjectData, useProjectList } from "../projects/ProjectData";
import type { Scope } from "../projects/store";
import { useTerminalFocus } from "./focus";
import { NewSessionMenu } from "./NewSessionMenu";
import { openPopout } from "./popout";
import { SessionProjectDialog } from "./SessionProjectDialog";
import { SessionRow } from "./SessionRow";
import s from "./TerminalPage.module.css";
import type { Session } from "./useSessions";

const TITLES = { all: "전체 터미널", unlinked: "미연결 터미널", project: "프로젝트 터미널" };
/** The home folder as `~`; other folders, and every folder while home is unknown, stay as they are. */
function shortFolder(path: string, home?: string) {
  if (!home) return path;
  if (path === home) return "~";
  return path.startsWith(`${home}/`) ? `~${path.slice(home.length)}` : path;
}

export function SessionList({
  sessions,
  loading,
  failed,
  scope,
  disabled,
  focusedSession,
  onRetry,
  onOpen,
  onNew,
  onMoveToSplit,
  onEnded,
}: {
  sessions: Session[];
  loading: boolean;
  failed: boolean;
  scope: Scope;
  disabled: boolean;
  focusedSession?: string;
  onRetry: () => void;
  onOpen: (id: string) => void;
  onNew: (command?: string, attachZellij?: string, label?: string) => Promise<boolean>;
  onMoveToSplit?: (id: string, dir: "row" | "column") => void;
  onEnded: (id: string) => void;
}) {
  const rename = useRpcMutation("terminal.rename");
  const close = useRpcMutation("terminal.close");
  const cache = useQueryClient();
  const bells = useTerminalFocus((state) => state.bells);
  const [editing, setEditing] = useState<string>();
  const [title, setTitle] = useState("");
  const [ending, setEnding] = useState<Session>();
  // Held here: the row goes away when its shell leaves the list, and the dialog must not.
  const [linking, setLinking] = useState<Session>();
  const [error, setError] = useState<string>();
  const [query, setQuery] = useState("");
  const home = useRpcQuery("system.info", {}).data?.homeDir;
  // Only the list of everything names each shell's project.
  const shared = useOptionalProjectData();
  const own = useProjectList(!shared && scope.kind === "all");
  const projects = shared ?? own;
  const projectName = (id?: string | null) => {
    if (scope.kind !== "all") return undefined;
    if (!id) return "미연결";
    const name = projects.data?.items.find((project) => project.id === id)?.name;
    return name ?? (projects.data || projects.isError ? "프로젝트 확인 불가" : undefined);
  };
  const needle = query.trim().toLowerCase();
  const rows = sessions
    .map((session) => {
      const full = session.currentPath ?? session.cwd;
      return { session, folder: { full, short: shortFolder(full, home) } };
    })
    .filter(({ session, folder }) =>
      [session.title, folder.short, folder.full].some((text) => text.toLowerCase().includes(needle)),
    );
  const busy = useRef(false);
  const save = async (id: string) => {
    if (busy.current || !title.trim()) return;
    busy.current = true;
    setError(undefined);
    try {
      await rename.mutateAsync({ id, title: title.trim() });
      setEditing(undefined);
      await cache.invalidateQueries({ queryKey: ["terminal.list"] });
    } catch {
      setError("이름을 바꾸지 못했습니다. 다시 시도하세요");
    } finally {
      busy.current = false;
    }
  };
  const end = async (session: Session) => {
    if (busy.current || session.kind === "agent") return;
    busy.current = true;
    setEnding(undefined);
    setError(undefined);
    try {
      await close.mutateAsync({ id: session.id });
      onEnded(session.id);
      await cache.invalidateQueries({ queryKey: ["terminal.list"] });
    } catch {
      setError(`${session.title} 터미널을 끝내지 못했습니다. 다시 시도하세요`);
    } finally {
      busy.current = false;
    }
  };
  return (
    <div className={s.list}>
      <header className={s.header}>
        <h2>{TITLES[scope.kind]}</h2>
        <Button disabled={disabled} onClick={() => void onNew()}>
          새 터미널
        </Button>
        <NewSessionMenu disabled={disabled} onNew={onNew} />
      </header>
      <div className={s.find}>
        <input
          type="search"
          aria-label="터미널 목록에서 찾기"
          placeholder="터미널 목록에서 찾기"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      </div>
      {error && (
        <p role="alert" className={s.error}>
          {error}
        </p>
      )}
      {failed ? (
        <ErrorState title="터미널 목록을 불러오지 못했습니다" action={<Button onClick={onRetry}>다시 시도</Button>} />
      ) : loading ? (
        <p role="status">터미널 목록을 불러오고 있습니다</p>
      ) : !sessions.length ? (
        <EmptyState title="터미널이 없습니다" />
      ) : !rows.length ? (
        <EmptyState title="일치하는 터미널이 없습니다" />
      ) : null}
      {rows.map(({ session, folder }) => (
        <SessionRow
          key={session.id}
          session={session}
          projectName={projectName(session.projectId)}
          folder={folder}
          bell={!!bells[session.id]}
          draft={editing === session.id ? title : undefined}
          renaming={rename.isPending}
          closing={close.isPending}
          focusedSession={focusedSession}
          onOpen={() => onOpen(session.id)}
          onDraft={(draft) => {
            setEditing(draft === undefined ? undefined : session.id);
            setTitle(draft ?? "");
          }}
          onSave={() => void save(session.id)}
          onPopout={() => {
            void openPopout("terminal", session.id).catch(() => setError("새 창을 열지 못했습니다. 다시 시도하세요"));
          }}
          onChangeProject={() => setLinking(session)}
          onMoveToSplit={onMoveToSplit && ((dir) => onMoveToSplit(session.id, dir))}
          onEnd={() => {
            if (confirmPolicy("terminal.close") === "always") setEnding(session);
          }}
        />
      ))}
      {linking && <SessionProjectDialog session={linking} onClose={() => setLinking(undefined)} />}
      <ConfirmDialog
        open={!!ending}
        title={`터미널 끝내기 · ${ending?.title ?? ""}`}
        body="이 터미널에서 실행 중인 명령이 종료됩니다."
        confirmLabel="터미널 끝내기"
        onCancel={() => setEnding(undefined)}
        onConfirm={() => {
          if (ending) void end(ending);
        }}
      />
    </div>
  );
}
