import { useEffect, useRef } from "react";
import { useRpcQuery } from "../../../../rpc/query";
import { useRpcSession } from "../../../../rpc/RpcProvider";
import { Button } from "../../../../ui";
import { type AgentTask, toolLabel } from "../../model";
import { QuoteList } from "../../quotes/QuoteList";
import { sourceText } from "../../quotes/quote";
import { PassingButton } from "../toComposer";
import { shown } from "../unseen";
import { ignoreHeld } from "../useHeadSaid";
import { fileName } from "./fileKind";
import { ImageView } from "./ImageView";
import s from "./Parts.module.css";
import { disputedQuotes, useParts } from "./parts";
import { imageLimit, insertText, limitText, removeUnknown, retryUpload, stopUpload, usePicks } from "./upload";

export function FileButton({ take }: { take?: (files: File[]) => void }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        onChange={(event) => {
          take?.(Array.from(event.currentTarget.files ?? []));
          event.currentTarget.value = "";
        }}
      />
      <Button
        data-parts=""
        aria-disabled={!take || undefined}
        title={take ? undefined : "대화를 읽은 뒤 파일을 넣을 수 있습니다."}
        onClick={() => {
          if (take) input.current?.click();
        }}
      >
        파일 넣기
      </Button>
    </>
  );
}

function Unsupported({ profile }: { profile: string }) {
  const profiles = useRpcQuery("agents.profiles", {}).data?.items;
  return <span>{shown(toolLabel(profiles, profile))}는 그림을 받지 않습니다.</span>;
}
export function PartsRow({ task, disabled, tool }: { tool?: string; task: AgentTask; disabled: boolean }) {
  const { client, state } = useRpcSession();
  const { id } = task;
  const picks = usePicks(id);
  // Two successive rechecks can both say "again" with different saved comments.
  const conflict = useParts((state) => state.conflicts)[id];
  const parts = useParts((state) => state.parts[id]);
  useEffect(() => {
    if (state === "ready") void removeUnknown(client, id);
  }, [state, client, id]);
  const limit = imageLimit(parts?.images ?? []);
  // The daemon returns the bytes along with metadata. Resolve only one missing size at a time.
  const restoring = parts?.images.find((image) => !image.size)?.id;
  const remove = (image: string, name: string, at: number, off = disabled) => (
    <PassingButton
      aria-label={`빼기 · 파일 ${at + 1} ${shown(fileName(name))}`}
      size="sm"
      off={off}
      onClick={() => stopUpload(client, id, image)}
    >
      빼기
    </PassingButton>
  );
  return (
    <div className={s.parts} data-parts="">
      {[...(parts?.images ?? []), ...picks].map((row, at) => {
        if ("id" in row)
          return (
            <div className={s.item} key={row.id} data-image={row.id} data-state="ready">
              <ImageView task={id} image={row.id} meta={row} draft restore={row.id === restoring} />
              {remove(row.id, row.name, at)}
            </div>
          );
        const { image, name, size, sent, state, url, text, quoting, unsupported, message, retry } = row;
        return (
          <div
            key={image}
            className={s.item}
            data-image={text ? undefined : image}
            data-state={text ? undefined : state}
          >
            {url ? (
              <ImageView task={id} image={image} meta={{ id: image, name, mime: "", size }} url={url} draft />
            ) : (
              <span>
                {shown(name)} · {size.toLocaleString("ko-KR")} B
              </span>
            )}
            {state === "sending" && <progress aria-label={shown(name)} value={sent} max={size} />}
            {unsupported && <Unsupported profile={task.profile} />}
            {text && (
              <PassingButton size="sm" off={quoting || disabled} onClick={() => void insertText(id, image)}>
                {quoting ? "비밀을 확인하는 중…" : "글로 넣기"}
              </PassingButton>
            )}
            {message && <span role="alert">{message}</span>}
            {retry && (
              <PassingButton size="sm" off={disabled} onClick={() => retryUpload(id, image)}>
                다시 시도
              </PassingButton>
            )}
            {remove(image, name, at, quoting || disabled)}
          </div>
        );
      })}
      {parts?.pending
        .filter((p) => !picks.some((row) => row.image === p.id))
        .map((p, at) => (
          <div className={s.item} key={p.id} data-image={p.id} data-state="pending">
            <span>
              {shown(fileName(p.name))}: 다 올리지 못했습니다. 다른 창에서 올리는 중이 아니면 빼고 다시 넣으세요.
            </span>
            {remove(p.id, p.name, parts.images.length + picks.length + at)}
          </div>
        ))}
      {conflict && (
        <div>
          <div role="alert">
            {conflict === "again"
              ? "그 사이 다른 창에서 그림이나 인용을 또 바꿨습니다. 다시 선택하세요."
              : "다른 창에서 그림이나 인용을 바꿨습니다. 어느 내용을 쓸지 선택하세요."}
          </div>
          {disputedQuotes(id).map(({ quote, at, removed, other }) => (
            <div key={quote.id} className={s.item}>
              {other ? (
                <label>
                  저장한 의견 · 인용 {at} {sourceText(quote.source)}
                  <textarea rows={2} readOnly value={other.note} placeholder="의견 없음" />
                </label>
              ) : (
                <span>
                  인용 {at} {sourceText(quote.source)} · 다른 창에서 이 인용을 뺐습니다.
                </span>
              )}
              {removed && <span>이 창에서 이 인용을 뺐습니다.</span>}
            </div>
          ))}
          <PassingButton
            size="sm"
            off={disabled}
            onKeyDown={ignoreHeld}
            onClick={() => useParts.getState().resolve(id, true)}
          >
            이 창의 변경 유지
          </PassingButton>
          <PassingButton
            size="sm"
            off={disabled}
            onKeyDown={ignoreHeld}
            onClick={() => useParts.getState().resolve(id, false)}
          >
            저장한 내용 사용
          </PassingButton>
        </div>
      )}
      {limit && <p role="alert">{limitText(limit)}</p>}
      <QuoteList tool={tool} task={id} disabled={disabled} />
    </div>
  );
}
