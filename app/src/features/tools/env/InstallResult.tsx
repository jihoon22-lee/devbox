import { useState } from "react";
import { Button } from "../../../ui";
import { openPopout } from "../../terminal/popout";
import type { useInstall } from "./useInstall";

/** What the last installation said, and the way back to its terminal. */
export function InstallResult({ install }: { install: ReturnType<typeof useInstall> }) {
  const [failed, setFailed] = useState(false);
  const { notice, sessionId } = install;
  return (
    <>
      {notice && <p role="status">{notice}</p>}
      {sessionId && (
        <Button
          size="sm"
          onClick={() => {
            setFailed(false);
            void openPopout("terminal", sessionId).catch(() => setFailed(true));
          }}
        >
          설치 터미널 열기
        </Button>
      )}
      {failed && <p role="status">터미널을 열지 못했습니다</p>}
    </>
  );
}
