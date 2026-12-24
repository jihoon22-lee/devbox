import { Activity, Box, FileText, FolderGit2, Play, SquareDashed, SquareTerminal } from "lucide-react";
import type { ReactNode } from "react";
import { NotePane } from "../features/notes/NotePane";
import { ContainerPane } from "../features/runs/ContainerPane";
import { RunPane } from "../features/runs/RunPane";
import { SystemPane } from "../features/runs/SystemPane";
import { GitPane } from "../features/source/GitPane";
import { openNewTerminal } from "../features/terminal/newTerminal";
import { openPopout } from "../features/terminal/popout";
import { TerminalPane } from "../features/terminal/TerminalPane";
import { ToolsPane } from "../features/tools/ToolsPane";
import { useStartSource } from "../shell/startSource";
import { Button, EmptyState } from "../ui";
import { sourceOfEmpty } from "./menus";
import { closeTargets } from "./open";
import { usePane } from "./pane";
import { type Target, type TargetOf, targetKey } from "./target";

export interface PaneKind<K extends Target["kind"]> {
  icon: ReactNode;
  render(target: TargetOf<K>): ReactNode;
  /** The menu's [새 창으로]. Only returns the promise: the menu says when it fails. */
  popout?(target: TargetOf<K>): Promise<unknown>;
  /** A screen that takes the focus itself once it is ready: a shell, an editor. */
  ownsFocus?: boolean;
  /** Splits the pane itself. Without it an empty pane opens beside. */
  split?(target: TargetOf<K>, place: "right" | "down"): void;
}
export type PaneKinds = { [K in Target["kind"]]?: PaneKind<K> };

export const FirstScreen = () => <EmptyState title="왼쪽 목록에서 항목을 선택하세요" />;

/** A pane split off another one hands on the folder that one was in. */
function EmptyPane({ id }: { id: string }) {
  const { active } = usePane();
  useStartSource("page", active ? sourceOfEmpty(id) : undefined);
  return <FirstScreen />;
}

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
  // Source files move here with their section.
  document: {
    icon: <FileText size={14} />,
    ownsFocus: true,
    render: (target) =>
      target.root === "vault" ? (
        <NotePane path={target.path} />
      ) : (
        <CannotOpen onClose={() => void closeTargets([targetKey(target)])} />
      ),
  },
  run: { icon: <Play size={14} />, render: (target) => <RunPane id={target.id} /> },
  container: { icon: <Box size={14} />, render: (target) => <ContainerPane id={target.id} /> },
  source: { icon: <FolderGit2 size={14} />, render: (target) => <GitPane projectId={target.projectId} /> },
  page: {
    icon: <Activity size={14} />,
    // The other pages move here with their sections.
    render: (target) =>
      target.name === "system" ? (
        <SystemPane />
      ) : target.name === "tools" ? (
        <ToolsPane />
      ) : (
        <CannotOpen onClose={() => void closeTargets([`page:${target.name}`])} />
      ),
  },
  empty: { icon: <SquareDashed size={14} />, render: (target) => <EmptyPane id={target.id} /> },
};
