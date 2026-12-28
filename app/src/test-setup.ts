import "@testing-library/jest-dom/vitest";
// Not the plain entry: that one sets up a clean-up as well, which is for the tests that import it.
import { configure } from "@testing-library/react/pure";
import { afterEach, vi } from "vitest";

// On a busy PC what a test waits for often takes longer than the usual second.
configure({ asyncUtilTimeout: 5000 });
afterEach(() => vi.restoreAllMocks());

// jsdom has no Web Locks. Grant uncontended synchronous storage operations
// immediately, but another window must wait until the current one leaves.
if (typeof navigator !== "undefined" && !navigator.locks) {
  const held = new Map<string, Promise<void>>();
  Object.defineProperty(navigator, "locks", {
    configurable: true,
    value: {
      async request(
        name: string,
        options: LockOptions | LockGrantedCallback,
        callback?: LockGrantedCallback,
      ): Promise<unknown> {
        const run = typeof options === "function" ? options : callback!;
        const { ifAvailable, signal } = typeof options === "function" ? {} : options;
        signal?.throwIfAborted();
        const prior = held.get(name);
        if (prior) {
          if (ifAvailable) return run(null);
          if (signal) {
            await new Promise<void>((resolve, reject) => {
              const abort = () => reject(signal.reason);
              signal.addEventListener("abort", abort, { once: true });
              void prior.then(() => {
                signal.removeEventListener("abort", abort);
                resolve();
              });
            });
          } else await prior;
          return this.request(name, options, callback);
        }
        let release!: () => void;
        held.set(
          name,
          new Promise<void>((resolve) => {
            release = resolve;
          }),
        );
        try {
          const value = run({ name, mode: "exclusive" });
          if (value && typeof value.then === "function") return await value;
          return value;
        } finally {
          held.delete(name);
          release();
        }
      },
    },
  });
}

// jsdom lays nothing out and has no such method. An editor (CodeMirror) measures its text with it.
if (typeof Range !== "undefined" && !Range.prototype.getClientRects)
  Object.defineProperty(Range.prototype, "getClientRects", {
    configurable: true,
    writable: true,
    value: () => [],
  });
