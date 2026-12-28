import { useEffect, useRef, useState } from "react";
import { Button } from "../../../../ui";
import { SAID_MS, useSay } from "../Spoken";

export function Copy({
  text,
  label = "복사",
  className,
  onFail,
}: {
  /** A function: made only when it is asked for. */
  text: string | (() => string);
  label?: string;
  className?: string;
  /** Says that it failed, in place of the button. */
  onFail?(): void;
}) {
  const say = useSay();
  const [said, setSaid] = useState<string>();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    let now: string | undefined = "복사했습니다";
    try {
      await navigator.clipboard.writeText(typeof text === "string" ? text : text());
    } catch {
      onFail?.();
      now = onFail ? undefined : "복사하지 못했습니다";
    }
    setSaid(now);
    if (now) say(now);
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setSaid(undefined), SAID_MS);
  };
  return (
    <Button size="sm" className={className} onClick={() => void copy()}>
      {said ?? label}
    </Button>
  );
}
