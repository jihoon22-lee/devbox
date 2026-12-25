export const PACE_MS = 1_000;

/** The first changed() reads at once; after that, however often it is called, the pacer starts reads
 *  at least PACE_MS apart. A running read is never cancelled, and a change during it is read once
 *  more after it ends.
 *  now() does not wait for the interval; during a read it reads again as soon as that one ends. Call
 *  it only when a user action ended, for [다시 시도], and on showing again or reconnecting. */
export interface Pacer {
  changed(): void;
  now(): void;
  stop(): void;
}

export function pacer(read: () => Promise<unknown>): Pacer {
  let running = false;
  let dirty = false;
  let urgent = false;
  let stopped = false;
  // Armed at each start. A timer, unlike a wall-clock difference, cannot be stalled by a clock jump.
  let cooling: ReturnType<typeof setTimeout> | undefined;

  const next = () => {
    if (stopped || running || !dirty || (cooling !== undefined && !urgent)) return;
    clearTimeout(cooling);
    cooling = setTimeout(() => {
      cooling = undefined;
      next();
    }, PACE_MS);
    dirty = urgent = false;
    running = true;
    const ended = () => {
      running = false;
      next();
    };
    // A failed read is the query's to show; the next change reads again either way.
    void read().then(ended, ended);
  };

  return {
    changed() {
      dirty = true;
      next();
    },
    now() {
      dirty = urgent = true;
      next();
    },
    stop() {
      stopped = true;
      clearTimeout(cooling);
    },
  };
}
