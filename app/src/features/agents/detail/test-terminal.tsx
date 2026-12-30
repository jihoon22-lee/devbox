import { useEffect, useRef } from "react";

// Like xterm, only a new request rechecks the latest focus permission.
export function TerminalView({ focusRequest, mayFocus }: { focusRequest?: number; mayFocus?(): boolean }) {
  const input = useRef<HTMLInputElement>(null);
  const allowed = useRef(mayFocus);
  allowed.current = mayFocus;
  useEffect(() => {
    if (focusRequest !== undefined && (allowed.current?.() ?? true)) input.current?.focus();
  }, [focusRequest]);
  return (
    <input ref={input} aria-label="터미널 입력" data-testid="terminal" data-focus-request={focusRequest ?? "none"} />
  );
}
