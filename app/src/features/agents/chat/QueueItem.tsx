import type { ReactNode } from "react";
import type { QueueChange, QueuedInstruction } from "../../../rpc/gen/rpc";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import { contentText } from "./content";
import type { Feed } from "./feed";
import { Copy } from "./markdown/CodeBlock";
import { Images } from "./parts/ImageView";
import q from "./Queue.module.css";
import { useEditLocked } from "./queueEditing";
import { QueueButton, QueueRow, QueueText, useQueueWork } from "./queueParts";
import { changeInstead } from "./queueReturns";
import { useRecordCheck } from "./recordCheck";
import { PassingButton } from "./toComposer";
import { toolText } from "./toolText";
import { useConversation } from "./useFeed";

const NO_RECORD = "이 도구의 기록으로는 확인할 수 없습니다. 대화와 작업 폴더를 보고 정하세요.";

/** `look`: what comes before anything else, if there is a way to find out whether it arrived. */
const unsureText = (look = "") => `전달 확인 안 됨.${look} 저절로 다시 보내지 않습니다.`;
const LOOK = " 먼저 [도구 기록에서 확인]을 누르세요.";
const LOOK_LATER = " 답변이 끝난 뒤 먼저 [도구 기록에서 확인]을 누르세요.";

/** One instruction that is not finished: where it is, and what can be done with it now. */
export function QueueItem({ feed, task, item }: { feed: Feed; task: AgentTask; item: QueuedInstruction }): ReactNode {
  const { id, state, version, content, reason } = item;
  const { status, first, off, change, takeBack, check, edit } = useQueueWork();
  const direct = useConversation(feed, (now) => now.queue.direct === id);
  const { history, resend } = toolText(useConversation(feed, (now) => now.tool) ?? "");
  const locked = useEditLocked(task.id);
  const checked = useRecordCheck(task.id);
  const found = checked?.instruction === id ? checked.state : undefined;

  const unknown = state === "unknown";
  const refused = state === "refused";
  const editable = refused || state === "queued";
  const next = status >= 17 && status <= 20 ? "설정이 걸리면 보냄" : "먼저 보냄";
  const says = state === "sending" ? "보내는 중" : state === "queued" && direct ? next : undefined;
  // Where the conversation cannot go on, [재연결] of the status line does the same.
  const looks = unknown && history && status > 6;
  const look = !looks || found === "reading" || found === "notFound" ? "" : status < 21 ? LOOK_LATER : LOOK;
  const finish = (next: QueueChange) => () => changeInstead(task.id, id, () => change(next));
  const buttons = (about: string) => {
    const shared = { at: id, off: found === "reading", "aria-describedby": about };
    return (
      <>
        {looks && (
          <QueueButton
            {...shared}
            name="도구 기록에서 확인"
            waits="확인하는 중…"
            variant={first === id ? "primary" : undefined}
            off={status < 21 || checked?.state === "reading"}
            title={
              status < 21
                ? "답변이 끝난 뒤 확인할 수 있습니다"
                : "도구를 다시 열어 그 기록에 이 지시가 있는지 봅니다. 지시는 보내지 않습니다."
            }
            run={() => check(id)}
          />
        )}
        {unknown && (
          <QueueButton
            {...shared}
            name="전달됨으로 표시"
            waits="표시하는 중…"
            run={finish({ type: "settle", instruction: id, delivered: true })}
          />
        )}
        {refused && (
          // The same text again. The queue stopped as it was refused, so nothing goes out before [계속].
          <QueueButton
            {...shared}
            name="전송 예약"
            waits="예약하는 중…"
            run={finish({ type: "edit", instruction: id, version, content })}
          />
        )}
        {editable && (
          <PassingButton
            size="sm"
            aria-describedby={about}
            off={off || locked}
            title={locked ? "고치고 있는 예약을 먼저 저장하거나 취소하세요" : undefined}
            onClick={() => edit(item)}
          >
            고치기
          </PassingButton>
        )}
        {(unknown || refused) && (
          <QueueButton {...shared} name="초안으로 되돌리기" waits="되돌리는 중…" run={() => takeBack(item)} />
        )}
        {editable && (
          <QueueButton
            {...shared}
            name="지우기"
            waits="지우는 중…"
            run={finish({ type: "remove", instruction: id, version })}
          />
        )}
        {/* Only the first instruction of the conversation goes into the new task that is offered instead. */}
        {status === 4 && <Copy text={contentText(content)} />}
      </>
    );
  };
  return (
    <QueueRow instruction={id}>
      <QueueText instruction={id} content={content} says={says}>
        {buttons}
      </QueueText>
      {content.type === "text" && <Images task={task.id} images={content.images} />}
      {unknown && <p className={q.unsure}>{unsureText(look)}</p>}
      {refused && <p className={s.note}>{`도구가 거절했습니다${reason ? `: ${reason}` : ""}`}</p>}
      {unknown && !history && <p className={s.note}>{resend ? `${NO_RECORD} ${resend}` : NO_RECORD}</p>}
      {unknown && (
        // There before its words are: not every screen reader reads a box that comes with them.
        <div role="status" className={s.note}>
          {found === "reading" && "도구의 기록을 확인하는 중…"}
          {found === "notFound" && "도구의 기록에서 찾지 못했습니다. 대화와 작업 폴더를 보고 직접 정하세요."}
          {found === "unread" && "기록을 확인하지 못했습니다. 다시 확인하세요."}
        </div>
      )}
    </QueueRow>
  );
}
