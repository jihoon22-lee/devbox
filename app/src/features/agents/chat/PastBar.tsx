import { type ReactNode, useState } from "react";
import type { TaskRef } from "../../../rpc/gen/rpc";
import { messageFor } from "../../../rpc/messages";
import { useRpcQuery } from "../../../rpc/query";
import { mainWindow } from "../../../shell/mainWindow";
import { openMain } from "../../../shell/openMain";
import { Button } from "../../../ui";
import { composing } from "../../../workbench/input";
import { openTarget } from "../../../workbench/open";
import { HANDOVER_TITLE, HandoverDialog } from "../handover/HandoverDialog";
import { DeleteMenu } from "../history/DeleteHistory";
import { closedText, inOneLine } from "../history/historyText";
import { HANDOVER } from "../limits";
import { type AgentTask, isChat } from "../model";
import { CarryOn } from "../past/CarryOn";
import s from "./PastBar.module.css";

function Linked({ label, task }: { label: string; task: TaskRef }) {
  const open = () =>
    // A popout has no tabs of its own.
    mainWindow() ? void openTarget({ kind: "agent", id: task.id }, { place: "preview" }) : openMain({ agent: task.id });
  return (
    <Button size="sm" variant="ghost" className={s.linked} onClick={open}>
      <span>{`${label}: ${inOneLine(task.title)}`}</span>
    </Button>
  );
}

/** In the place of the writing box of a conversation that is over: when it ended, and what goes before and after it. */
export function PastBar({ task, handover = HANDOVER }: { task: AgentTask; handover?: boolean }): ReactNode {
  const [open, setOpen] = useState(false);
  const { data, error, refetch, isFetching } = useRpcQuery("agents.past", { id: task.id });
  return (
    <div role="group" aria-label="지난 대화" className={s.past}>
      <p>{closedText(task.closedMs ?? task.updatedMs)}에 끝낸 대화입니다. 읽기만 할 수 있습니다.</p>
      {error && (
        <p role="alert">
          {messageFor(error.code, error.detail).title}{" "}
          <Button size="sm" onClick={() => void refetch()}>
            다시 시도
          </Button>
        </p>
      )}
      {data?.after.map((after) => (
        <Linked key={after.id} label="이어서 한 작업" task={after} />
      ))}
      {data?.before && <Linked label="앞의 작업" task={data.before} />}
      {data && !isFetching && !error && <CarryOn task={task} carryOn={data.carryOn} />}
      {handover && isChat(task) && data && !isFetching && !error && data.carryOn.state !== "held" && (
        <Button
          variant={data.carryOn.state === "no" ? "primary" : "secondary"}
          onClick={() => !composing() && setOpen(true)}
        >
          {HANDOVER_TITLE}
        </Button>
      )}
      {open && handover && isChat(task) && <HandoverDialog key={task.id} task={task} onClose={() => setOpen(false)} />}
      {/* The header of a task that ended in a terminal has it. */}
      {isChat(task) && <DeleteMenu task={task} />}
    </div>
  );
}
