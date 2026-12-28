import { useEffect, useRef, useState } from "react";
import type { ChatConversation, PastReason, TerminalPlan } from "../../../rpc/gen/rpc";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog, Menu, type MenuItem } from "../../../ui";
import { composing, startedHere } from "../../../workbench/input";
import { isPaneVisible } from "../../../workbench/open";
import { usePane } from "../../../workbench/pane";
import type { Feed } from "../chat/feed";
import { partsOf, useParts, wasDeleted } from "../chat/parts/parts";
import { useEditLocked } from "../chat/queueEditing";
import { asRpcError, unanswered } from "../chat/submission";
import { shown } from "../chat/unseen";
import { useAskFirst } from "../chat/useAskFirst";
import { useConversation } from "../chat/useFeed";
import { useAgentResult } from "../detail/data";
import { dismissMove, type MoveCopy, moveOf, reserveMove } from "../detail/drafts";
import { writing as locked } from "../detail/writing";
import { FolderConsent } from "../handover/ConfirmReceiver";
import { HANDOVER_TITLE, HandoverDialog } from "../handover/HandoverDialog";
import type { AgentTask } from "../model";
import { useAgentsUi } from "../ui";
import { pastText, toolName } from "./carryText";
import { receiveMove } from "./MoveNotices";
import { attachmentProblem, reservations, useAttachmentProblem, visitQueue, writingProblem } from "./moveWriting";
import { TerminalSettings } from "./ResumeTerminal";
import { terminalRights } from "./terminalRights";

function blocked(chat: ChatConversation, plan?: TerminalPlan) {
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
  if (!plan) return "터미널 시작 명령을 확인하는 중…";
  if (!plan.used) return "첫 지시를 보낸 뒤에 옮길 수 있습니다.";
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

export function ToTerminal({
  feed,
  task,
  onMoved,
  handover,
}: {
  handover: boolean;
  feed: Feed;
  task: AgentTask;
  onMoved?: () => void;
}) {
  const { key: paneKey } = usePane();
  const chat = useConversation(feed);
  const [plan, setPlan] = useState<TerminalPlan>();
  const [consent, setConsent] = useState(false);
  const [planError, setPlanError] = useState("");
  const [changed, setChanged] = useState(false);
  const [menu, setMenu] = useState(false);
  const [, refreshWriting] = useState(0);
  const sequence = useRef(0);
  const edit = useEditLocked(task.id);
  const shownImages = useParts(({ parts }) => parts[task.id]?.images);
  const [open, setOpen] = useState(false);
  const attachment = useAttachmentProblem(task.id, menu || open);
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const sending = useRef(false);
  const staged = useRef<MoveCopy | undefined>(undefined);
  const { state, client } = useRpcSession();
  const apply = useAgentResult();
  const move = useRpcMutation("agents.to_terminal");
  const ask = useAskFirst();
  const load = async () => {
    const mine = ++sequence.current;
    setConsent(false);
    setPlan(undefined);
    setPlanError("");
    try {
      const next = await client.call("agents.terminal_plan", { id: task.id });
      if (mine === sequence.current) setPlan(next);
    } catch (cause) {
      const error = asRpcError(cause);
      if (mine === sequence.current) setPlanError(shown(messageText(error.code, error.detail, error.diagnosticId)));
    }
  };
  useEffect(() => {
    if (!menu && !open) return;
    const changed = (event: StorageEvent) => {
      if (!event.key || ["devbox.agentDrafts", "devbox.chatSubmits"].includes(event.key)) refreshWriting((n) => n + 1);
    };
    window.addEventListener("storage", changed);
    return () => window.removeEventListener("storage", changed);
  }, [menu, open]);
  const [passing, setPassing] = useState(false);
  if (!chat) return null;
  const terminal = !chat.tool.startsWith("registered:");
  if (!terminal && !handover) return null;

  const writing = menu || open ? writingProblem(chat) : undefined;
  const reason =
    writing ??
    (planError || blocked(chat, plan)) ??
    attachment ??
    (edit
      ? "전송 예약 수정을 마친 뒤에 옮길 수 있습니다."
      : state !== "ready"
        ? "연결된 뒤에 옮길 수 있습니다."
        : undefined);
  const needsConsent = plan?.folderSettings === "confirm";
  const waiting = needsConsent && !consent;
  const { count, images } = counts(chat);
  const tool = toolName(chat.tool);
  const submit = async () => {
    if (waiting || reason || sending.current || composing() || !plan) return;
    const stayed = startedHere();
    sending.current = true;
    setBusy(true);
    setFailure("");
    try {
      const result = await ask.run("터미널로 옮기기", async (answers) => {
        const ready = await locked(() => {
          const now = feed.conversation();
          // The other window's updated selection may precede its storage event.
          useParts.getState().change(task.id, (parts) => parts);
          if (attachmentProblem(task.id)) return false;
          if (now && writingProblem(now)) {
            refreshWriting((n) => n + 1);
            return false;
          }
          if (
            !now ||
            now.generation !== chat.generation ||
            blocked(now, plan) ||
            JSON.stringify(reservations(chat).versions) !== JSON.stringify(reservations(now).versions) ||
            images !== counts(now).images ||
            JSON.stringify(shownImages?.map((row) => row.id) ?? []) !==
              JSON.stringify(partsOf(task.id).images.map((row) => row.id))
          ) {
            setFailure("대화가 바뀌었습니다. 다시 확인하세요.");
            return false;
          }
          const { text, versions } = reservations(now);
          const kept = moveOf(task.id);
          const owner = kept && staged.current ? staged.current.owner : crypto.randomUUID();
          const copy = text ? { text, owner } : undefined;
          if (!reserveMove(task.id, copy)) {
            setFailure(
              kept
                ? "결과 확인 필요. 보관한 전송 예약을 먼저 확인하세요."
                : "전송 예약을 저장하지 못했습니다. 저장 공간을 확인한 뒤 다시 시도하세요.",
            );
            return false;
          }
          staged.current = copy;
          return { versions, owned: !kept };
        });
        if (ready === undefined) setFailure("전송 예약을 저장하지 못했습니다. 창을 다시 열고 시도하세요.");
        if (!ready) return;
        try {
          return await move.mutateAsync({
            id: task.id,
            generation: plan.generation,
            plan: plan.plan,
            reservations: ready.versions,
            stopRunning: false,
            ...answers,
          });
        } catch (cause) {
          const copy = staged.current;
          if (copy && ready.owned && !unanswered(asRpcError(cause))) {
            await locked(() => dismissMove(task.id, copy));
            staged.current = undefined;
          }
          throw cause;
        }
      });
      if (!result) return;
      await receiveMove(client, chat, result, staged.current);
      staged.current = undefined;
      setOpen(false);
      if (wasDeleted(task.id)) return;
      apply(result.task);
      if (stayed() && !composing() && (!paneKey || isPaneVisible(paneKey))) {
        if (onMoved) onMoved();
        else useAgentsUi.getState().setDetailTab(task.id, "terminal");
      }
    } catch (cause) {
      const error = asRpcError(cause);
      if (unanswered(error) && staged.current) {
        setFailure("결과 확인 필요. 전송 예약을 보관했습니다. 작업이 터미널로 옮겨졌는지 먼저 확인하세요.");
        return;
      }
      if (error.code === "agents.state_changed" || error.code === "agents.chat_changed") {
        setChanged(true);
        await load();
        return;
      }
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
  const go = () => {
    if (!busy && !composing()) {
      setOpen(false);
      visitQueue(task.id);
    }
  };
  const items: MenuItem[] = [];
  if (terminal)
    items.push({
      label: "터미널에서 계속",
      note: reason,
      disabled: !!reason,
      afterClose: true,
      onSelect: () => {
        if (reason || composing()) return;
        setFailure("");
        setOpen(true);
      },
    });
  if (terminal && writing) items.push({ label: "예약 목록으로 가기", afterClose: true, onSelect: go });
  if (terminal && planError) items.push({ label: "다시 시도", stay: true, onSelect: () => void load() });
  if (handover)
    items.push({
      label: HANDOVER_TITLE,
      afterClose: true,
      onSelect: () => {
        if (!composing()) setPassing(true);
      },
    });
  return (
    <>
      <Menu
        onOpenChange={(value) => {
          setMenu(value && terminal);
          if (value && terminal) {
            setChanged(false);
            void load();
          }
        }}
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
        items={items}
      />
      {passing && handover && <HandoverDialog key={task.id} task={task} onClose={() => setPassing(false)} />}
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
              <Button
                variant="primary"
                aria-disabled={busy || !!reason || waiting || undefined}
                onClick={() => void submit()}
              >
                {busy ? "옮기는 중…" : failure ? "다시 시도" : "터미널로 옮기기"}
              </Button>
            </>
          }
        >
          <p>
            {tool}를 끝내고 같은 대화를 터미널에서 엽니다. 이 작업은 터미널 작업이 됩니다. 터미널에서는 모델과 권한이
            여기서 고른 것과 다를 수 있습니다.
          </p>
          {changed && <p role="alert">대화 설정이 바뀌었습니다. 다시 확인하세요.</p>}
          {plan && (
            <>
              <p>{terminalRights(chat, plan)}</p>
              <TerminalSettings plan={plan} />
              {needsConsent && <FolderConsent checked={consent} disabled={busy} choose={setConsent} />}
            </>
          )}
          {planError && <Button onClick={() => void load()}>다시 시도</Button>}
          {writing && (
            <Button aria-disabled={busy || undefined} onClick={go}>
              예약 목록으로 가기
            </Button>
          )}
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
              <p>옮기기 전에 예약한 글을 이 기기에 보관합니다. 결과가 확인되지 않으면 작업에서 꺼낼 수 있습니다.</p>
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
