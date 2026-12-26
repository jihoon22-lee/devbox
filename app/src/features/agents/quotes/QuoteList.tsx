import { type ReactNode, useState } from "react";
import s from "../chat/parts/Parts.module.css";
import { useParts } from "../chat/parts/parts";
import { PassingButton } from "../chat/toComposer";
import { shown } from "../chat/unseen";
import { useDrafts } from "../detail/drafts";
import { INPUT_BYTES, QUOTES } from "../limits";
import { QuoteBody } from "./QuoteDialog";
import { bytesOf, claudeFiles, instructionOf, type Quote, sourceText } from "./quote";

export function QuoteList({ task, disabled, tool }: { task: string; disabled: boolean; tool?: string }): ReactNode {
  const quotes = useParts((state) => state.parts[task]?.quotes);
  const text = useDrafts((state) => state.text[task] ?? "");
  const bytes = bytesOf(text, quotes ?? []);
  const files = tool === "claude" && quotes?.length ? claudeFiles(instructionOf("", quotes)) : undefined;
  return (
    <>
      {files && <p role="status">{files}</p>}
      {quotes?.map((quote, index) => (
        <QuoteRow at={index + 1} key={quote.id} task={task} quote={quote} disabled={disabled} />
      ))}
      {(bytes >= INPUT_BYTES * 0.9 || (quotes?.length ?? 0) >= QUOTES * 0.9) && (
        <p role="status">
          남은 양 {Math.max(0, INPUT_BYTES - bytes)} B · 인용 {Math.max(0, QUOTES - (quotes?.length ?? 0))}개
        </p>
      )}
    </>
  );
}
function QuoteRow({ task, quote, disabled, at }: { at: number; task: string; quote: Quote; disabled: boolean }) {
  const [expanded, expand] = useState(false);
  const { id, source, text, masked, note } = quote;
  const label = `인용 ${at} ${sourceText(source)}`;
  const change = (note: string) =>
    useParts.getState().change(task, (now) => ({
      ...now,
      quotes: now.quotes.map((q) => (q.id === id ? { ...q, note, edit: crypto.randomUUID() } : q)),
    }));
  return (
    <div className={s.item} data-quote={id} data-changed={quote.changed}>
      <strong>{sourceText(source)}</strong>
      {quote.changed && <span>{quote.changed === "unknown" ? "지금 내용과 견줄 수 없습니다" : "바뀜"}</span>}
      <button type="button" aria-expanded={expanded} className={s.line} onClick={() => expand(!expanded)}>
        {shown(text.split("\n", 1)[0]!) || "전체 보기"}
      </button>
      {expanded ? <QuoteBody quote={quote} /> : !!masked && <span>비밀 {masked}곳을 가렸습니다</span>}
      <textarea
        aria-label={`이 부분에 대한 의견 · ${label}`}
        placeholder="이 부분에 대한 의견"
        rows={1}
        value={note}
        readOnly={disabled}
        aria-disabled={disabled || undefined}
        onChange={(event) => {
          if (!disabled) change(event.target.value);
        }}
      />
      <PassingButton
        size="sm"
        aria-label={`빼기 · ${label}`}
        off={disabled}
        onClick={() => useParts.getState().sent(task, { images: [], quotes: [id] })}
      >
        빼기
      </PassingButton>
    </div>
  );
}
