import { useLayoutEffect, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { startedHere } from "../../../workbench/input";
import { visibleTrustText as visible } from "../../projects/visibleTrustText";
import { errorText } from "../actions";
import { checkOnce, once } from "./once";
import { closingDatabase, useDialogDraft } from "./rowChanges";

export const unsureText = "만들어졌는지 확인하지 못했습니다.";
export function failure(error: unknown) {
  return visible(errorText(error));
}
export function requestId() {
  return { clientRequestId: crypto.randomUUID() };
}
export async function lookup<T>(request: Promise<T>) {
  try {
    return await request;
  } catch (error) {
    if (error instanceof RpcError && error.code === "notes.not_found") return null;
    throw error;
  }
}
export interface Taken {
  path: string;
  free: string;
}
export function collision(error: RpcError) {
  if (error.code !== "notes.id_taken") return;
  return error.detail as Taken;
}

type RowIntent = { key: string; name: string; id: string };

/** Keep the exact check that belongs to a lost answer. Rechecking never repeats a write. */
export function useCreation<T>(
  done: (result: T, here: () => boolean) => Promise<void> | void,
  refused: (error: RpcError) => void,
  dirty: boolean,
  rowCreation = false,
) {
  const { client, state } = useRpcSession();
  const [busy, wait] = useState(false);
  const [message, tell] = useState("");
  const frozen = useDialogDraft(dirty || busy || !!message);
  const composing = useRef(false);
  const composition = {
    onCompositionStart() {
      composing.current = true;
    },
    onCompositionEnd() {
      composing.current = false;
    },
  };
  const pending = useRef<() => Promise<T | null>>(undefined);
  const alive = useRef(true);
  const sending = useRef(false);
  // The only ambiguous operation is the exact submission whose answer was lost.
  const lost = useRef<RowIntent>(undefined);
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const [needsReview, requireReview] = useState(false);
  async function review(refresh: () => Promise<boolean>) {
    if (closingDatabase() || sending.current || state !== "ready" || !needsReview) return false;
    sending.current = true;
    wait(true);
    try {
      if (await refresh()) {
        requireReview(false);
        tell("새 정의를 읽었습니다. 값을 확인하고 다시 시도해 주세요.");
        return true;
      }
      tell("같은 데이터베이스의 새 정의를 읽지 못했습니다.");
      return false;
    } catch (error) {
      tell(failure(error));
      return false;
    } finally {
      sending.current = false;
      wait(false);
    }
  }
  const run = async (send?: () => Promise<T>, verify = pending.current, intent?: () => RowIntent) => {
    if (closingDatabase() || !verify || sending.current || state !== "ready" || !!send === !!pending.current) return;
    const stayed = startedHere();
    const check = () => {
      if (intent) lost.current = intent();
      return verify();
    };
    sending.current = true;
    wait(true);
    tell("");
    try {
      let result = send ? await once(client, send, check) : await checkOnce(client, check);
      if (
        rowCreation &&
        "refused" in result &&
        intent &&
        lost.current?.key === intent().key &&
        collision(result.refused)
      ) {
        const previous = result;
        result = await checkOnce(client, check);
        if ("absent" in result) result = previous;
      }
      pending.current = undefined;
      if ("done" in result) {
        const live = alive.current;
        await done(result.done, () => live && stayed());
      } else if ("unsure" in result) {
        pending.current = verify;
        tell(unsureText);
      } else if ("refused" in result) {
        const error = result.refused;
        if (
          error.code === "notes.state_changed" &&
          (error.detail as { what?: string } | undefined)?.what === "definition"
        )
          requireReview(true);
        refused(error);
      } else tell("만들지 못했습니다.");
    } finally {
      sending.current = false;
      wait(false);
    }
  };
  const unsure = !!pending.current;
  return {
    composing,
    composition,
    client,
    busy,
    offline: state !== "ready",
    locked: frozen || busy || unsure,
    needsReview,
    requireReview,
    review,
    unsure,
    lost,
    run,
    tell,
    message,
    alive,
  };
}
