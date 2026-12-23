import { SquareDashed } from "lucide-react";
import type { ReactNode } from "react";
import { Button, EmptyState } from "../ui";
import type { Target, TargetOf } from "./target";

export interface PaneKind<K extends Target["kind"]> {
  icon: ReactNode;
  render(target: TargetOf<K>): ReactNode;
  /** The menu's [새 창으로]. */
  popout?(target: TargetOf<K>): Promise<unknown>;
  /** A screen that takes the focus itself once it is ready: a shell, an editor. */
  ownsFocus?: boolean;
}
export type PaneKinds = { [K in Target["kind"]]?: PaneKind<K> };

export const FirstScreen = () => <EmptyState title="왼쪽 목록에서 항목을 선택하세요" />;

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
  empty: { icon: <SquareDashed size={14} />, render: () => <FirstScreen /> },
};
