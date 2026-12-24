import type { ReactNode } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { Button } from "../../../ui";
import { openNewTerminal } from "../../terminal/newTerminal";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import type { SuggestNow } from "./suggest";
import { toolText } from "./toolText";

/** Under the box while something is looked for: why there is no list, and where the other commands are. */
export function SuggestLine({
  now,
  task,
  tool,
  popout,
}: {
  now: SuggestNow;
  task: AgentTask;
  /** `ChatConversation.tool`. */
  tool: string;
  /** Shown in a popout window, which has no place for a terminal. */
  popout?: boolean;
}): ReactNode {
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  const profile = popout ? undefined : profiles?.find(({ id }) => id === task.profile);
  return (
    <p className={s.suggest}>
      {/* Always there, so that a change of it is read out. */}
      <span role="status">{now.found?.note}</span> {toolText(tool).terminal}{" "}
      {profile && (
        <Button
          size="sm"
          // The focus stays where the text is.
          onMouseDown={(event) => event.preventDefault()}
          // A held Enter clicks again and again.
          onKeyDown={(event) => {
            if (event.repeat) event.preventDefault();
          }}
          onClick={() =>
            void openNewTerminal({
              at: { folder: task.workdir },
              command: profile.command,
              label: profile.label,
            })
          }
        >
          터미널에서 열기
        </Button>
      )}
    </p>
  );
}
