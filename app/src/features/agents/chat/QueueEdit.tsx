import { type ReactNode, useContext, useEffect, useLayoutEffect, useRef } from "react";
import type { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { useRpcMutation } from "../../../rpc/query";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { TextArea } from "../../../ui";
import { useKept } from "../../../workbench/kept";
import { usePreferences } from "../../settings/preferences";
import { isModifier, keysText } from "../detail/composeKey";
import {
  composingDrafts,
  editStored,
  markSending,
  sameEdit,
  samePictures,
  sharedDraft,
  storedEdits,
  useDrafts,
  useSending,
} from "../detail/drafts";
import { useComposeKeys } from "../detail/useComposeKeys";
import { writing } from "../detail/writing";
import type { AgentTask } from "../model";
import s from "./Chat.module.css";
import { contentKey, contentOf, contentText } from "./content";
import type { Feed } from "./feed";
import { Images } from "./parts/ImageView";
import { persistedImages } from "./parts/parts";
import q from "./Queue.module.css";
import { type EditPlace, editPlace, type QueueEditing, savingKey, useQueueEdits } from "./queueEditing";
import { QueueRow, useQueueWork } from "./queueParts";
import { changeInstead, ReturnStorage } from "./queueReturns";
import { asRpcError, intoDraft } from "./submission";
import { PassingButton, ToComposerContext } from "./toComposer";
import { codeOf, HIDDEN } from "./unseen";
import { sentTextOf, useConversation, useFates, useSentText } from "./useFeed";

const HERE = "고친 글은 여기에 있습니다.";
/** What is said above the box. */
function placeText(place: EditPlace): string | undefined {
  switch (place.state) {
    case "changed":
      return `다른 창에서 고쳤습니다: ${contentText(place.content)}`;
    case "sending":
      return `지금 이 지시를 보내는 중이라 고칠 수 없습니다. ${HERE}`;
    case "unknown":
      return `이 지시를 보냈지만 전달을 확인하지 못했습니다. ${HERE}`;
    case "sent":
      return `그 사이 이 지시를 보냈습니다. ${HERE}`;
    case "checking":
      return "예약이 어떻게 되었는지 확인하는 중…";
    case "removed":
      return `다른 창에서 이 예약을 지웠습니다. ${HERE}`;
    case "unsure":
      return `이 예약이 목록에 없습니다. 이미 보냈을 수 있으니 대화에서 확인하세요. ${HERE}`;
  }
}

/** Whether the box itself tells why a save was too late. */
const tells = (before: EditPlace, now: EditPlace) =>
  now.state === "changed"
    ? before.state !== "changed" || contentKey(before.content) !== contentKey(now.content)
    : now.state !== "open";

/** The instruction that is being edited. It stays where it was in the list also after its row is gone. */
export function QueueEdit({ feed, task }: { feed: Feed; task: AgentTask }): ReactNode {
  const edit = useQueueEdits(({ edits }) => edits[task.id]);
  return edit ? <Box key={edit.instruction} feed={feed} id={task.id} edit={edit} /> : null;
}

function Box({ feed, id, edit }: { feed: Feed; id: string; edit: QueueEditing }) {
  const { instruction } = edit;
  const { focused } = useQueueWork();
  const { state } = useRpcSession();
  const change = useRpcMutation("agents.queue");
  const enterSends = usePreferences((preferences) => preferences.enterSends);
  const toComposer = useContext(ToComposerContext);
  const queue = useConversation(feed, (now) => now.queue);
  const [gone] = useFates(feed, [instruction]);
  const sentText = useSentText(feed, instruction);
  const place = editPlace(edit, queue?.items ?? [], gone!, sentText);

  const key = savingKey(id, instruction);
  // Outside this screen: after a look at another tab it is still on its way.
  const saving = useSending(({ keys }) => !!keys[key]);
  const [failure, setFailure] = useKept<RpcError | string | undefined>(`chat.queueEdit:${key}`, undefined);
  const alternatives = useDrafts((state) => state.alternatives[id]);
  const others = alternatives
    ? [storedEdits()[id], ...alternatives].filter((row): row is QueueEditing => !!row && !sameEdit(row, edit))
    : [];
  const unsaved = useQueueEdits((state) => state.unsaved[id] === edit);
  /** The edit as it is now, unless it was closed. */
  const held = () => {
    const now = useQueueEdits.getState().edits[id];
    return now?.instruction === instruction ? now : undefined;
  };
  const close = () => {
    useQueueEdits.getState().set(id);
    markSending(key, false);
    setFailure(undefined);
  };
  const saved = place.state === "saved";
  // biome-ignore lint/correctness/useExhaustiveDependencies: Once, as it is seen to be saved.
  useLayoutEffect(() => {
    if (saved) close();
  }, [saved]);

  const box = useRef<HTMLTextAreaElement>(null);
  // Only of a press on [고치기]: a tab that is drawn again takes no focus.
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || focused.current !== instruction) return;
    focused.current = undefined;
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  }, [focused, instruction]);

  const save = async () => {
    const mine = held();
    const generation = feed.conversation()?.generation;
    if (!mine || generation === undefined || state !== "ready" || useSending.getState().keys[key]) return;
    if (!mine.text.trim() || (place.state !== "open" && place.state !== "changed")) return;
    const { version } = place;
    const content = contentOf(mine);
    markSending(key, true);
    setFailure(undefined);
    let refused: RpcError | undefined;
    try {
      const ready = await writing(() => {
        if (held() !== mine || composingDrafts.has(key)) return "changed";
        // A stale save must not put back images either author removed.
        const shared = storedEdits()[id];
        if (shared?.instruction === mine.instruction && !samePictures(shared, mine)) {
          const images = mine.images?.filter((image) => shared.images?.includes(image));
          if (images?.length !== mine.images?.length) {
            useQueueEdits.getState().set(id, { ...mine, images });
            return "changed";
          }
        }
        return editStored(id, mine) ? "ready" : "storage";
      });
      if (ready !== "ready") {
        markSending(key, false);
        if (ready !== "changed") setFailure("예약 편집본을 저장하지 못했습니다. 두 창의 글과 저장 공간을 확인하세요.");
        return;
      }
      await changeInstead(id, instruction, () =>
        change.mutateAsync({ id, generation, change: { type: "edit", instruction, version, content } }),
      );
    } catch (failed) {
      if (failed instanceof ReturnStorage) {
        markSending(key, false);
        if (held() === mine) setFailure(failed.message);
        return;
      }
      refused = asRpcError(failed);
    }
    // Closed or explained by the list as it is after it.
    const late = refused?.code === "agents.instruction_changed";
    if (!refused || late) await feed.restate();
    // Closed meanwhile, as the list told of the saved text. That ended the save too.
    if (held() !== mine) return;
    if (!refused) return close();
    markSending(key, false);
    const items = feed.conversation()?.queue.items ?? [];
    const now = editPlace(mine, items, feed.gone(instruction), sentTextOf(feed, instruction));
    if (!late || !tells(place, now)) setFailure(refused);
  };
  /** A button, not the key: only it may write over the text of another window. */
  const pressed = useRef(false);
  const { field, submit } = useComposeKeys(key, () => {
    const replaces = pressed.current;
    pressed.current = false;
    if (place.state === "open" || replaces) void save();
  });
  useEffect(() => () => void composingDrafts.delete(key), [key]);
  const press = () => {
    pressed.current = true;
    submit();
  };
  const move = () => {
    const mine = held();
    if (!mine) return;
    const content = contentOf(mine);
    void writing(() => {
      if (held() !== mine || composingDrafts.has(key) || composingDrafts.has(id)) return;
      if (mine.text.trim() || mine.images?.length) {
        const inserted = intoDraft(id, mine.text, content.type === "command" ? content.name : undefined, mine.images);
        if (!inserted || sharedDraft(id) !== "same" || !persistedImages(id, mine.images ?? [])) {
          setFailure("초안을 저장하지 못했습니다. 고친 글을 여기에 보관했습니다.");
          return;
        }
      }
      close();
      toComposer();
    });
  };

  if (saved) return null;
  const row = queue?.items.find((item) => item.id === instruction);
  const savable = place.state === "open" || place.state === "changed";
  const content = contentOf(edit);
  // One that goes first goes out of a stopped queue too.
  const warns = place.state === "open" && row?.state === "queued" && !queue?.paused && queue?.direct !== instruction;
  return (
    <QueueRow instruction={instruction}>
      <div role="status" className={q.place}>
        {placeText(place)}
        {place.state === "changed" && place.content.type === "text" && (
          <Images task={id} images={place.content.images} />
        )}
      </div>
      <Images
        task={id}
        images={edit.images}
        off={saving}
        remove={(at) => {
          const mine = held();
          if (mine && !useSending.getState().keys[key])
            useQueueEdits.getState().set(id, { ...mine, images: mine.images?.filter((_, i) => i !== at) });
        }}
      />
      <TextArea
        {...field}
        ref={box}
        aria-label="예약한 지시"
        value={edit.text}
        readOnly={saving}
        maxRows={8}
        onChange={(event) => useQueueEdits.getState().set(id, { ...edit, text: event.target.value })}
        onKeyDown={(event) => {
          if (!isModifier(event)) pressed.current = false;
          field.onKeyDown(event);
        }}
        onCompositionStart={(event) => {
          composingDrafts.add(key);
          field.onCompositionStart(event);
        }}
        onCompositionEnd={(event) => {
          composingDrafts.delete(key);
          field.onCompositionEnd(event);
        }}
      />
      {others.length > 0 && (
        <details>
          <summary>다른 창에서 고친 글도 보관했습니다</summary>
          {others.map((other) => (
            <div key={JSON.stringify(other)}>
              <pre>{other.text.replace(HIDDEN, (char) => codeOf(char.codePointAt(0)!))}</pre>
              <Images task={id} images={other.images} />
              <PassingButton
                size="sm"
                off={saving}
                onClick={async () => {
                  const moved = await writing(() => {
                    if (held() !== edit || composingDrafts.has(key) || useSending.getState().keys[key]) return;
                    if (!editStored(id, edit) || !editStored(id, other)) return false;
                    setFailure(undefined);
                    useQueueEdits.setState(({ edits }) => ({ edits: { ...edits, [id]: other } }));
                    return true;
                  });
                  if (!moved && held() === edit)
                    setFailure("두 편집본의 저장을 확인하지 못했습니다. 다른 창의 글과 저장 공간을 확인하세요.");
                }}
              >
                다른 편집본 열기
              </PassingButton>
            </div>
          ))}
        </details>
      )}
      {unsaved && !failure && (
        <p role="alert">예약 편집본을 저장하지 못했습니다. 창을 닫기 전에 저장 공간을 확인하세요.</p>
      )}
      {typeof failure === "string" ? (
        <p role="alert">{failure}</p>
      ) : (
        savable && failure && <p role="alert">{messageText(failure.code, failure.detail, failure.diagnosticId)}</p>
      )}
      <div className={s.status}>
        {/* One each: a press meant for [저장] does not replace what another window wrote. */}
        {place.state === "open" && (
          <PassingButton key="save" size="sm" off={saving || state !== "ready"} onClick={press}>
            {saving ? "저장하는 중…" : "저장"}
          </PassingButton>
        )}
        {place.state === "changed" && (
          <PassingButton key="replace" size="sm" off={saving || state !== "ready"} onClick={press}>
            {saving ? "바꾸는 중…" : "이 글로 바꾸기"}
          </PassingButton>
        )}
        {!savable && place.state !== "checking" && (
          <PassingButton size="sm" off={saving} onClick={move}>
            초안으로 옮기기
          </PassingButton>
        )}
        {place.state !== "checking" && (
          <PassingButton size="sm" off={saving} onClick={close}>
            취소
          </PassingButton>
        )}
        {place.state === "open" && <span>{keysText(enterSends, "저장")}</span>}
        {savable && content.type === "command" && <span>명령으로 보냅니다: /{content.name}</span>}
      </div>
      {warns && (
        <p className={s.note}>차례가 오면 고치기 전의 글이 나갑니다. 오래 고치려면 먼저 [예약 멈추기]를 누르세요.</p>
      )}
    </QueueRow>
  );
}
