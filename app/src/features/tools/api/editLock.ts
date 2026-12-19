import { useCallback, useLayoutEffect, useRef } from "react";
import { flushSync } from "react-dom";
import { create } from "zustand";

export const useApiClosing = create(() => false);
let pendingWrites = 0;
let activeInputs = 0;
let readGeneration = 0;

/** Reads can be abandoned. Once closing begins, their replies stay stale even after rollback. */
export function beginApiRead() {
  if (useApiClosing.getState()) return;
  const generation = readGeneration;
  return () => generation === readGeneration;
}

/** Start synchronously and keep the same owner across the lookup, prompts and write. */
export function holdRequestName() {
  activeInputs++;
  return () => {
    activeInputs--;
  };
}
export const canOpenApiFile = () => !useApiClosing.getState() && activeInputs === 0 && pendingWrites === 0;

/** A write can replace a draft or its baseline after the editor has unmounted. */
export function apiDraftWrite<A extends unknown[], T>(work: (...args: A) => Promise<T>) {
  return async (...args: A) => {
    if (useApiClosing.getState()) return;
    pendingWrites++;
    try {
      return await work(...args);
    } finally {
      pendingWrites--;
    }
  };
}

/** Includes CodeMirror and fields in React portals. Do not steal focus during an IME composition. */
export function useApiEditor() {
  const composing = useRef<{ ended: boolean } | null>(null);
  const finish = useCallback(() => {
    if (composing.current) activeInputs--;
    composing.current = null;
  }, []);
  useLayoutEffect(() => finish, [finish]);
  return {
    inert: useApiClosing(),
    onCompositionStartCapture() {
      if (useApiClosing.getState()) return;
      if (!composing.current) activeInputs++;
      composing.current = { ended: false };
    },
    onCompositionEndCapture() {
      const own = composing.current;
      if (!own) return;
      // Some browsers deliver the final input after compositionend.
      own.ended = true;
      setTimeout(() => {
        if (composing.current === own) finish();
      }, 0);
    },
    onChangeCapture() {
      if (composing.current?.ended) finish();
    },
  };
}

export const canFreezeApi = canOpenApiFile;

export function freezeApi(signal: AbortSignal) {
  if (signal.aborted || !canFreezeApi()) return false;
  readGeneration++;
  signal.addEventListener("abort", () => useApiClosing.setState(false), { once: true });
  // Even a hidden window must render its inert controls before an affirmative native ACK.
  flushSync(() => useApiClosing.setState(true));
  return !signal.aborted && pendingWrites === 0 && activeInputs === 0;
}
