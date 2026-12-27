import { EmptyState } from "../../../ui";
import { requestFocus } from "../../../workbench/open";
import { usePane } from "../../../workbench/pane";
import { TerminalView } from "../../terminal/deferredTerminal";
import { ShellElsewhere } from "../../terminal/ShellElsewhere";
import { useShellPlace } from "../../terminal/shown";
import type { AgentTask } from "../model";
import s from "./Detail.module.css";

/** The shell of an open task, which one place of the window shows at a time. */
function TaskShell(props: { id: string; focusRequest?: number; mayFocus?: () => boolean }) {
  const { key: paneKey } = usePane();
  const place = useShellPlace(props.id, "agent");
  const takeHere = () => {
    place.take();
    // The button goes with the notice: the frame holds the focus until the screen is ready for it.
    if (paneKey) requestFocus(paneKey);
  };
  if (place.elsewhere) return <ShellElsewhere at={place.elsewhere} from="agent" onTake={takeHere} />;
  return place.here ? <TerminalView {...props} /> : null;
}

export function TerminalTab({
  task,
  focusRequest,
  mayFocus,
}: {
  task: AgentTask;
  focusRequest?: number;
  mayFocus?: () => boolean;
}) {
  return task.terminalId ? (
    <div className={s.terminal}>
      {task.state === "closed" ? (
        <TerminalView id={task.terminalId} readOnly />
      ) : (
        <TaskShell id={task.terminalId} focusRequest={focusRequest} mayFocus={mayFocus} />
      )}
    </div>
  ) : (
    <EmptyState
      title="연결된 터미널이 없습니다"
      body={
        task.state === "closed"
          ? "닫힌 작업의 기록을 확인하세요."
          : task.reason === "claude_conversation_missing"
            ? "[새 대화로 시작]을 선택하면 이 폴더에서 Claude Code를 엽니다."
            : "재개하면 터미널을 다시 엽니다."
      }
    />
  );
}
