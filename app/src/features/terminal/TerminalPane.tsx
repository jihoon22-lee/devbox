import { useEffect, useRef, useState } from "react";
import { useStartSource } from "../../shell/startSource";
import { Button, EmptyState } from "../../ui";
import { closeTargets, requestFocus } from "../../workbench/open";
import { usePane } from "../../workbench/pane";
import { targetKey } from "../../workbench/target";
import { TerminalView } from "./deferredTerminal";
import { useBells } from "./focus";
import { ShellElsewhere } from "./ShellElsewhere";
import { useShellPlace } from "./shown";
import s from "./TerminalPage.module.css";
import { useSessions } from "./useSessions";

export function TerminalPane({ id }: { id: string }) {
  const { key: paneKey, active, focusRequest, holdsFocus } = usePane();
  const list = useSessions({ poll: false, shownId: id });
  // Attach only once the list says the shell is alive, and stay attached while the list is read again.
  const [confirmed, setConfirmed] = useState<string>();
  const alive = list.items.some((session) => session.id === id && session.alive);
  if (alive && confirmed !== id) setConfirmed(id);
  const shown = alive || confirmed === id;
  useStartSource("page", active && shown ? { kind: "terminal", id } : undefined);
  const place = useShellPlace(shown ? id : undefined, "terminal");
  const takeHere = () => {
    place.take();
    // The button goes with the notice: the frame holds the focus until the screen is ready for it.
    if (paneKey) requestFocus(paneKey);
  };
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (active) useBells.getState().clear(id);
  }, [active, id]);
  return (
    <div ref={box} className={s.pane} data-terminal-session={id} onFocusCapture={() => useBells.getState().clear(id)}>
      {shown && place.elsewhere ? (
        <ShellElsewhere at={place.elsewhere} from="terminal" onTake={takeHere} />
      ) : shown && !place.here ? null : shown ? (
        <TerminalView
          id={id}
          focusRequest={focusRequest}
          mayFocus={holdsFocus}
          onBell={() => {
            // The user hears and sees the bell of the pane they are typing in.
            if (!box.current?.contains(document.activeElement)) useBells.getState().ring(id);
          }}
          onClose={() => void closeTargets([targetKey({ kind: "terminal", id })])}
        />
      ) : list.isError ? (
        <EmptyState
          title="터미널 목록을 확인하지 못했습니다"
          action={<Button onClick={() => void list.refetch()}>다시 시도</Button>}
        />
      ) : (
        <EmptyState title="저장된 터미널을 확인하는 중…" />
      )}
    </div>
  );
}
