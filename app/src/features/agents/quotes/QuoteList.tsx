import type { ReactNode } from "react";
import s from "../chat/parts/Parts.module.css";
import { useParts } from "../chat/parts/parts";
import { PassingButton } from "../chat/toComposer";
import { shown } from "../chat/unseen";
import { sourceText } from "./quote";

export function QuoteList({ task, disabled }: { task: string; disabled: boolean }): ReactNode {
  const quotes = useParts((state) => state.parts[task]?.quotes);
  return quotes?.map(({ id, source, text, masked }) => (
    <div className={s.item} key={id} data-quote={id}>
      <strong>{sourceText(source)}</strong>
      <span className={s.line}>{shown(text.split("\n", 1)[0]!)}</span>
      {!!masked && <span>비밀 {masked}곳을 가렸습니다</span>}
      <PassingButton
        size="sm"
        off={disabled}
        onClick={() => useParts.getState().sent(task, { images: [], quotes: [id] })}
      >
        빼기
      </PassingButton>
    </div>
  ));
}
