import { type ReactNode, useEffect, useState } from "react";
import { useRpcQuery } from "../../../rpc/query";
import { Button } from "../../../ui";
import { openNewTerminal } from "../../terminal/newTerminal";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import type { SuggestNow } from "./suggest";
import { toolText } from "./toolText";

/** While files are looked for: that it takes long, and then what there is to say about what was found. */
function FileLine({ found }: { found: SuggestNow["found"] }): ReactNode {
  // Of the whole wait, also when another letter is looked for in the middle of it.
  const waiting = !found;
  const [long, setLong] = useState(false);
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setLong(true), 300);
    return () => {
      clearTimeout(timer);
      setLong(false);
    };
  }, [waiting]);
  return (
    <p className={s.suggest}>
      <span role="status">{found ? found.note : long && "파일을 찾는 중…"}</span>
    </p>
  );
}

type Props = {
  now: SuggestNow;
  task: AgentTask;
  /** `ChatConversation.tool`. */
  tool: string;
  /** Shown in a popout window, which has no place for a terminal. */
  popout?: boolean;
};

/** Under the box while something is looked for: why there is no list, and where the other commands are. */
export function SuggestLine(props: Props): ReactNode {
  return props.now.source === "path" ? <FileLine found={props.now.found} /> : <CommandLine {...props} />;
}

function CommandLine({ now, task, tool, popout }: Props): ReactNode {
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
