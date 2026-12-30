import { Activity, Bot, Box, FileText, Folder, FolderGit2, Play, SquareDashed, SquareTerminal } from "lucide-react";
import type { ReactNode } from "react";
import { GridPane } from "../features/agents/AgentGrid";
import { AgentPane } from "../features/agents/AgentPane";
import { keyId } from "../features/documents/offlineJournal";
import { FolderPane } from "../features/folders/FolderPane";
import { NotePane } from "../features/notes/NotePane";
import { openNotePopout } from "../features/notes/openNoteWindow";
import { SearchPage } from "../features/search/SearchPage";
import { toDocKey } from "../features/source/editor/location";
import { FilePane } from "../features/source/FilePane";
import { openNewTerminal } from "../features/terminal/newTerminal";
import { openPopout } from "../features/terminal/popout";
import { TerminalPane } from "../features/terminal/TerminalPane";
import { ToolsPane } from "../features/tools/ToolsPane";
import { Button, EmptyState } from "../ui";
import { deferredScreen } from "../ui/deferredScreen";
import { FirstScreen } from "./FirstScreen";
import { type Target, type TargetOf, targetKey } from "./target";

const HistoryPage = deferredScreen(
  "작업 기록",
  async () => (await import("../features/agents/history/HistoryPage")).HistoryPage,
);
const SettingsPage = deferredScreen(
  "설정",
  async () => (await import("../features/settings/SettingsPage")).SettingsPage,
);
const GitPane = deferredScreen("Git", async () => (await import("../features/source/GitPane")).GitPane);
const ContainerPane = deferredScreen(
  "컨테이너",
  async () => (await import("../features/runs/ContainerPane")).ContainerPane,
);
const RunPane = deferredScreen("실행", async () => (await import("../features/runs/RunPane")).RunPane);
const SystemPane = deferredScreen("시스템", async () => (await import("../features/runs/SystemPane")).SystemPane);

export interface PaneKind<K extends Target["kind"]> {
  icon: ReactNode;
  render(target: TargetOf<K>): ReactNode;
  /** The menu's [새 창으로]. Only returns the promise: the menu says when it fails. */
  popout?(target: TargetOf<K>): Promise<unknown>;
  /** A screen that takes the focus itself once it is ready: a shell, an editor. */
  ownsFocus?: boolean | ((target: TargetOf<K>) => boolean);
  /** Splits the pane itself. Without it an empty pane opens beside. */
  split?(target: TargetOf<K>, place: "right" | "down"): void;
}
export type PaneKinds = { [K in Target["kind"]]?: PaneKind<K> };

export function CannotOpen({ onClose }: { onClose: () => void }) {
  return (
    <EmptyState
      title="이 버전에서는 열 수 없는 탭입니다"
      body="새 버전에서 만든 탭이라 자리만 두었습니다."
      action={<Button onClick={onClose}>닫기</Button>}
    />
  );
}

export const KINDS: PaneKinds = {
  terminal: {
    icon: <SquareTerminal size={14} />,
    ownsFocus: true,
    render: (target) => <TerminalPane id={target.id} />,
    popout: (target) => openPopout("terminal", target.id),
    // A new shell in the folder of this one.
    split: (target, place) => void openNewTerminal({ place, beside: targetKey(target) }),
  },
  agent: {
    icon: <Bot size={14} />,
    render: (target) => <AgentPane id={target.id} />,
    popout: (target) => openPopout("agent", target.id),
  },
  folder: {
    icon: <Folder size={14} />,
    render: (target) => <FolderPane target={"task" in target ? { task: target.task } : { session: target.session }} />,
  },
  document: {
    icon: <FileText size={14} />,
    ownsFocus: true,
    render: (target) =>
      target.root === "vault" ? <NotePane path={target.path} /> : <FilePane docKey={toDocKey(target)} />,
    popout: (target) => (target.root === "vault" ? openNotePopout(target.path) : openPopout("code", keyId(target))),
  },
  run: { icon: <Play size={14} />, render: (target) => <RunPane id={target.id} /> },
  container: { icon: <Box size={14} />, render: (target) => <ContainerPane id={target.id} /> },
  source: { icon: <FolderGit2 size={14} />, render: (target) => <GitPane projectId={target.projectId} /> },
  page: {
    icon: <Activity size={14} />,
    ownsFocus: (target) => target.name === "search" || target.name === "agents-history",
    render: (target) =>
      target.name === "system" ? (
        <SystemPane />
      ) : target.name === "tools" ? (
        <ToolsPane />
      ) : target.name === "agents-grid" ? (
        <GridPane />
      ) : target.name === "agents-history" ? (
        <HistoryPage />
      ) : target.name === "search" ? (
        <SearchPage />
      ) : (
        <SettingsPage />
      ),
  },
  empty: {
    icon: <SquareDashed size={14} />,
    ownsFocus: true,
    render: (target) => <FirstScreen id={target.id} />,
  },
};
