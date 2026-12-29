// A mounted pane in a second WebView must not open another input stream
// while the first window is still resizing, reconnecting or composing text.
type View = {
  open(): void;
  suspend(): Promise<void>;
  elsewhere(): void;
  failed(): void;
};

// Each popout has its own document. Switching the agent's detail tab mounts
// a new terminal view inside the same window.
let openedPopout = false;

export function ownWriter(id: string, popout: boolean, view: View) {
  if (!navigator.locks || typeof BroadcastChannel === "undefined") {
    // Clients without the WebView APIs still use the workbench's per-pane
    // ownership. A preview never calls this function.
    view.open();
    return;
  }
  const name = `devbox:terminal:writer:${id}`;
  const channel = new BroadcastChannel(name);
  let disposed = false;
  let queued: AbortController | undefined;
  let release: (() => void) | undefined;
  const take = () => {
    if (!disposed && !release) channel.postMessage("take");
  };
  channel.onmessage = ({ data }) => {
    if (data !== "take") return;
    // The requester joined the queue before sending this. Yield older
    // reservations too, so a third window can get past a background tab.
    queued?.abort();
    release?.();
  };
  const hold = async (turn: AbortController) => {
    if (disposed || turn.signal.aborted) return;
    queued = undefined;
    const finished = new Promise<void>((done) => {
      release = done;
    });
    try {
      view.open();
      await finished;
    } finally {
      release = undefined;
      // Invalidate input before waiting for a late attach to return its ID.
      // Only after it has been closed may another window become the writer.
      await view.suspend();
    }
  };
  const acquire = async () => {
    let ask = popout && !openedPopout;
    if (popout) openedPopout = true;
    const first = new AbortController();
    queued = first;
    await navigator.locks.request(name, { ifAvailable: true }, async (lock) => {
      if (lock || first.signal.aborted) ask = false;
      if (lock) await hold(first);
    });
    while (!disposed) {
      view.elsewhere();
      const turn = new AbortController();
      queued = turn;
      const waiting = navigator.locks.request(name, { signal: turn.signal }, () => hold(turn));
      // Only a freshly opened popout or an explicit click requests control.
      // Returning to a background tab must never steal the other window's input.
      if (ask) take();
      ask = false;
      try {
        await waiting;
      } catch (error) {
        if (!turn.signal.aborted) throw error;
      }
    }
  };
  void acquire().catch(() => {
    if (!disposed) view.failed();
  });
  return {
    take,
    dispose() {
      if (disposed) return;
      disposed = true;
      queued?.abort();
      release?.();
      channel.close();
    },
  };
}
