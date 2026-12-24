import type { ReactNode } from "react";
import type { ChatOutput } from "../../../../rpc/gen/rpc";
import { Button } from "../../../../ui";
import { useLeavingButton } from "../CardButton";
import s from "../Chat.module.css";
import { CutMark } from "../CutMark";
import { leftOutText, openTail } from "../chatText";
import { Copy } from "../markdown/CodeBlock";
import { useOpened } from "../opened";
import { endText, tail } from "./summary";

export function LeftOut({ bytes }: { bytes: number }): ReactNode {
  const text = leftOutText(bytes);
  return text ? <p className={s.note}>{text}</p> : null;
}

/** What the text under it is, and the way to copy all of it. */
export function TextHead({ label, copy }: { label: string; copy?: string }): ReactNode {
  return (
    <div className={s.textHead}>
      <span>{label}</span>
      {copy && <Copy text={copy} />}
    </div>
  );
}

/** Shows the lines that were left out, and goes away. `cut`: what a copy says in its place. */
export function More({ lines, cut, onClick }: { lines: number; cut: string; onClick(): void }): ReactNode {
  // The list keeps the place of what is read.
  const button = useLeavingButton(true);
  return (
    <>
      <CutMark>{cut}</CutMark>
      <Button ref={button} size="sm" data-more onClick={onClick}>
        모두 보기 ({lines}줄)
      </Button>
    </>
  );
}

/** What a command or a tool put out: its end, where the reason of a failure stands, until all is asked for. */
export function Output({
  output: { text, leftOut },
  growing,
  keep,
  label,
}: {
  output: ChatOutput;
  growing: boolean;
  keep: string;
  label: string;
}): ReactNode {
  const [all, setAll] = useOpened(`${keep}:all`, false);
  const end = tail(text);
  // While it grows a piece costs the end only.
  const whole = growing ? openTail(text) : { text, cut: false };
  return (
    <>
      <TextHead label={label} copy={text} />
      <LeftOut bytes={leftOut} />
      {!text && !leftOut && <p className={s.note}>출력이 없습니다</p>}
      {end.cut && !all && <More lines={end.lines} cut={endText(text, end)} onClick={() => setAll(true)} />}
      {all && whole.cut && <p className={s.note}>앞부분은 끝난 뒤에 보입니다</p>}
      {text && <div className={s.code}>{all ? whole.text : end.shown}</div>}
    </>
  );
}
