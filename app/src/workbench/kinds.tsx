import { SquareDashed } from "lucide-react";
import type { ReactNode } from "react";
import { useStartSource } from "../shell/startSource";
import { Button, EmptyState } from "../ui";
import { sourceOfEmpty } from "./menus";
import { usePane } from "./pane";
import type { Target, TargetOf } from "./target";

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
  empty: { icon: <SquareDashed size={14} />, render: (target) => <EmptyPane id={target.id} /> },
};
