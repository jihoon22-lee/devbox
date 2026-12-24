/**
 * Requests about something that keeps changing, one at a time: the next goes out when `rest` ms passed
 * without a change and the last one was answered. `send` reads what is newest then; it gives nothing when
 * there is nothing to ask.
 */
export function inTurn(rest: number, send: () => Promise<unknown> | undefined) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let busy = false;
  let due = false;
  let over = false;
  const go = () => {
    // What still rests goes out with this one.
    clearTimeout(timer);
    due = busy;
    if (busy || over) return;
    const answer = send();
    if (!answer) return;
    busy = true;
    const done = () => {
      busy = false;
      if (due) go();
    };
    void answer.then(done, done);
  };
  return {
    changed(now = false): void {
      clearTimeout(timer);
      if (now) go();
      else timer = setTimeout(go, rest);
    },
    /** Sends nothing more. The answer still on its way is the caller's to drop. */
    stop(): void {
      over = true;
      clearTimeout(timer);
    },
  };
}
