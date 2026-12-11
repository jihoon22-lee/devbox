import type { SearchAddon } from "@xterm/addon-search";
import { useEffect, useRef, useState } from "react";
import { Button } from "../../ui";
import s from "./TerminalView.module.css";
export function TerminalSearch({ addon, onClose }: { addon?: SearchAddon; onClose: () => void }) {
  const [text, setText] = useState("");
  const [matched, setMatched] = useState<boolean>();
  const find = (previous: boolean) => {
    if (addon && text) setMatched(previous ? addon.findPrevious(text) : addon.findNext(text));
  };
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    input.current?.focus();
    return () => addon?.clearDecorations();
  }, [addon]);
  return (
    <div className={s.search}>
      <input
        ref={input}
        aria-label="터미널 검색"
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          setMatched(event.target.value ? addon?.findNext(event.target.value, { incremental: true }) : undefined);
          if (!event.target.value) addon?.clearDecorations();
        }}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.keyCode === 229) return;
          event.stopPropagation();
          if (event.key === "Enter") {
            event.preventDefault();
            find(event.shiftKey);
          }
          if (event.key === "Escape") {
            event.preventDefault();
            onClose();
          }
        }}
      />
      <Button size="sm" disabled={!text || !addon} onClick={() => find(true)}>
        이전
      </Button>
      <Button size="sm" disabled={!text || !addon} onClick={() => find(false)}>
        다음
      </Button>
      {matched === false && <span role="status">일치하는 내용이 없습니다</span>}
      <Button size="sm" onClick={onClose}>
        닫기
      </Button>
    </div>
  );
}
