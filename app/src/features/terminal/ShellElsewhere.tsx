import type { ReactNode } from "react";
import { Button, EmptyState } from "../../ui";
import type { ShellPlace } from "./shown";

function where(at: ShellPlace, from: ShellPlace): string {
  if (from === "bottom") return "본문 칸에서 보고 있습니다";
  if (at === "bottom") return "하단 터미널에서 보고 있습니다";
  return at === "agent" && from === "terminal" ? "에이전트 작업 칸에서 보고 있습니다" : "다른 칸에서 보고 있습니다";
}

/** Stands where the shell would be while another place of this window shows it. */
export function ShellElsewhere({ at, from, onTake }: { at: ShellPlace; from: ShellPlace; onTake(): void }): ReactNode {
  return (
    <EmptyState
      title={where(at, from)}
      body="한 셸은 한 곳에서만 입력을 받습니다."
      action={<Button onClick={onTake}>여기서 보기</Button>}
    />
  );
}
