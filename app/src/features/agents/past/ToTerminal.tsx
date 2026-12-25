import { useRef, useState } from "react";
import type { ChatConversation, PastReason } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog, Menu } from "../../../ui";
import { composing, startedHere } from "../../../workbench/input";
import { isPaneVisible } from "../../../workbench/open";
import { usePane } from "../../../workbench/pane";
import type { Feed } from "../chat/feed";
import { partsOf, useParts, wasDeleted } from "../chat/parts/parts";
import { useEditLocked } from "../chat/queueEditing";
import { asRpcError } from "../chat/submission";
import { shown } from "../chat/unseen";
import { useAskFirst } from "../chat/useAskFirst";
import { useConversation, usePositions } from "../chat/useFeed";
import { useAgentResult } from "../detail/data";
import type { AgentTask } from "../model";
import { useAgentsUi } from "../ui";
import { pastText, toolName } from "./carryText";
import { receiveMove } from "./MoveNotices";
import { terminalRights } from "./terminalRights";

function blocked(chat: ChatConversation, used: boolean) {
  if (
    chat.turn ||
    chat.stopping !== null ||
    chat.interrupting ||
    chat.compacting !== null ||
    chat.sending !== null ||
    chat.queue.items.some((i) => i.state === "sending")
  )
    return "답변이 끝난 뒤에 옮길 수 있습니다.";
  if (chat.requests.length) return "떠 있는 요청에 답한 뒤에 옮길 수 있습니다.";
  if (chat.queue.items.some((i) => i.state === "unknown")) return "지시가 전달됐는지 확인한 뒤에 옮길 수 있습니다.";
  if (!used) return "첫 지시를 보낸 뒤에 옮길 수 있습니다.";
}

function counts(chat: ChatConversation) {
  const reservations = chat.queue.items.filter((i) => i.state === "queued");
  return {
    count: reservations.length,
    images:
      partsOf(chat.id).images.length +
      reservations.reduce((n, { content }) => n + (content.type === "text" ? (content.images?.length ?? 0) : 0), 0),
  };
}

export function ToTerminal({ feed, task, onMoved }: { feed: Feed; task: AgentTask; onMoved?: () => void }) {
  const { key: paneKey } = usePane();
  const chat = useConversation(feed);
  const positions = usePositions(feed);
  const edit = useEditLocked(task.id);
  const pending = useParts(({ parts }) => parts[task.id]?.pending.length);
  useParts(({ parts }) => parts[task.id]?.images.length);
  const [open, setOpen] = useState(false);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);
  const { state } = useRpcSession();
  const apply = useAgentResult();
  const move = useRpcMutation("agents.to_terminal");
  const ask = useAskFirst();
  if (!chat || chat.tool.startsWith("registered:")) return null;

  const used = !!task.continues || feed.edges().older || positions.some((at) => feed.row(at)?.body.kind === "user");
  const reason =
    blocked(chat, used) ??
    (pending
      ? "그림을 올린 뒤에 옮길 수 있습니다."
      : edit
        ? "전송 예약 수정을 마친 뒤에 옮길 수 있습니다."
        : state !== "ready"
          ? "연결된 뒤에 옮길 수 있습니다."
          : undefined);
  const { count, images } = counts(chat);
  const tool = toolName(chat.tool);
  const rights = terminalRights(chat);
  const submit = async () => {
    if (reason || sending.current || composing()) return;
    const stayed = startedHere();
    sending.current = true;
    setBusy(true);
    setFailure("");
    try {
      const result = await ask.run("터미널로 옮기기", (answers) => {
        const now = feed.conversation();
        if (
          !now ||
          now.generation !== chat.generation ||
          blocked(now, used) ||
          rights !== terminalRights(now) ||
          count !== counts(now).count ||
          images !== counts(now).images
        ) {
          setFailure("대화가 바뀌었습니다. 다시 확인하세요.");
          return Promise.resolve(undefined);
        }
        return move.mutateAsync({ id: task.id, generation: chat.generation, stopRunning: false, ...answers });
      });
      if (!result) return;
      receiveMove(chat, result);
      setOpen(false);
      if (wasDeleted(task.id)) return;
      apply(result.task);
      if (stayed() && !composing() && (!paneKey || isPaneVisible(paneKey))) {
        if (onMoved) onMoved();
        else useAgentsUi.getState().setDetailTab(task.id, "terminal");
      }
    } catch (cause) {
      const error = asRpcError(cause);
      setFailure(
        error.code === "agents.past_unavailable"
          ? pastText((error.detail as { reason: PastReason }).reason, tool)
          : shown(messageText(error.code, error.detail, error.diagnosticId)),
      );
    } finally {
      sending.current = false;
      setBusy(false);
    }
  };
  const close = () => {
    if (!sending.current && !composing()) setOpen(false);
  };
  return (
    <>
      <Menu
        trigger={
          <Button
            size="sm"
            variant="ghost"
            onPointerDown={(event) => {
              if (composing()) event.preventDefault();
            }}
          >
            대화 메뉴
          </Button>
        }
        items={[
          {
            label: "터미널에서 계속",
            note: reason,
            disabled: !!reason,
            afterClose: true,
            onSelect: () => {
              if (!reason && !composing()) {
                setFailure("");
                setOpen(true);
              }
            },
          },
        ]}
      />
      {open && (
        <Dialog
          open
          onOpenChange={close}
          title="이 대화를 터미널로 옮길까요?"
          footer={
            <>
              <Button aria-disabled={busy || undefined} onClick={close}>
                취소
              </Button>
              <Button variant="primary" aria-disabled={busy || !!reason || undefined} onClick={() => void submit()}>
                {busy ? "옮기는 중…" : failure ? "다시 시도" : "터미널로 옮기기"}
              </Button>
            </>
          }
        >
          <p>
            {tool}를 끝내고 같은 대화를 터미널에서 엽니다. 이 작업은 터미널 작업이 됩니다. 터미널에서는 모델과 권한이
            여기서 고른 것과 다를 수 있습니다.
          </p>
          <p>{rights}</p>
          {chat.tool === "omp" && (
            <p>
              omp는 터미널에서 이 폴더의 omp 설정을 묻지 않고 쓰고, 따로 정해 두지 않았으면 명령도 묻지 않고 실행합니다.
            </p>
          )}
          <p>
            대화로 돌아오려면 터미널의 {tool}를 닫고 이 작업을 끝낸 뒤 [이어서 하기]를 누르세요. 두 곳에서 함께 쓸 수
            없습니다.
          </p>
          {count > 0 && (
            <>
              <p>전송 예약 {count}개는 취소되고 그 글은 터미널 작업의 초안에 들어갑니다.</p>
              <p>답을 받기 전에 데몬이나 창이 닫히면 취소한 글을 다시 받지 못합니다.</p>
            </>
          )}
          {images > 0 && <p>작성칸의 그림 {images}개는 함께 갈 수 없어 빠집니다.</p>}
          {reason && <p role="status">{reason}</p>}
          {failure && <p role="alert">{failure}</p>}
        </Dialog>
      )}
      {ask.dialogs}
    </>
  );
}
