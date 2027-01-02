import { useLayoutEffect, useRef, useState } from "react";
import { RpcError } from "../../../rpc/client";
import { messageText } from "../../../rpc/messages";
import { useRpc } from "../../../rpc/RpcProvider";
import { composing } from "../../../workbench/input";
import type { Feed } from "../chat/feed";
import { partsOf } from "../chat/parts/parts";
import { canPost, written } from "../chat/parts/status";
import { uploadsOf } from "../chat/parts/upload";
import { type Outgoing, outgoing, unknownRequests } from "../chat/submission";
import type { SendHow } from "../chat/useSend";
import { composingDrafts, draftOf, useSending } from "../detail/drafts";
import { INPUT_BYTES } from "../limits";
import { QUOTE_REFUSED } from "./addQuote";
import { instructionOf } from "./quote";
import { type Reviewed, reviewQuotes } from "./reviewQuotes";

type Action = SendHow | { stop: string };
type Check = { controller: AbortController; dismiss?: () => void };
interface Review {
  task: string;
  quotes: Reviewed[];
  approve(): void;
}
export function useQuoteCheck(feed: Feed, uncertain: boolean) {
  const { id } = feed;
  const client = useRpc();
  const [reading, read] = useState(false);
  const [question, ask] = useState<Review>();
  const [error, tell] = useState<string>();
  const active = useRef<Check>(undefined);
  const latest = useRef(uncertain);
  latest.current = uncertain;
  // biome-ignore lint/correctness/useExhaustiveDependencies: A new feed cancels the previous task’s press.
  useLayoutEffect(() => {
    read(false);
    ask(undefined);
    tell(undefined);
    return () => {
      active.current?.controller.abort();
      active.current?.dismiss?.();
      active.current = undefined;
    };
  }, [feed]);
  const cancel = () => {
    active.current?.controller.abort();
    active.current?.dismiss?.();
    active.current = undefined;
    read(false);
    ask(undefined);
  };
  const check = (
    how: Action,
    submit: (draft: Outgoing, generation: number, recheck?: () => Promise<Outgoing | undefined>) => Promise<void>,
  ) => {
    if (active.current || !written(id) || useSending.getState().keys[id] || client.state !== "ready") return;
    const generation = feed.conversation()?.generation;
    if (generation === undefined) return;
    const picked = partsOf(id);
    const files = uploadsOf(id);
    const draft = outgoing(id);
    const joining = typeof how === "object";
    const command = draft.content.type === "command";
    const connection = client.welcomeCount;
    let sending = false;
    const valid = () => {
      if (
        client.state !== "ready" ||
        client.welcomeCount !== connection ||
        (!sending && useSending.getState().keys[id]) ||
        feed.conversation()?.generation !== generation
      )
        return false;
      if (!latest.current && unknownRequests(id).some((key) => ["reading", "unsure"].includes(feed.gone(key))))
        return false;
      if (!canPost(id, command, joining) || (joining && "steer" in how && command)) return false;
      return partsOf(id) === picked && uploadsOf(id) === files && draftOf(id).version === draft.version;
    };
    if (!valid()) return;
    tell(undefined);
    if (!picked.quotes.length) return void submit(draft, generation);
    const token: Check = { controller: new AbortController() };
    active.current = token;
    let approved: Reviewed[] | undefined;
    const current = () =>
      active.current === token &&
      valid() &&
      !composing() &&
      !composingDrafts.has(id) &&
      (!joining ||
        ("stop" in how && sending) ||
        feed.conversation()?.turn?.id === ("stop" in how ? how.stop : how.steer));
    const verify = async (): Promise<Outgoing | undefined> => {
      while (current() && draft.content.type === "text") {
        read(true);
        let result: Awaited<ReturnType<typeof reviewQuotes>>;
        try {
          result = await reviewQuotes(client, picked.quotes, approved, token.controller.signal);
        } catch (error) {
          if (active.current === token)
            tell(
              error instanceof RpcError && error.code === "secrets_locked"
                ? "비밀 저장소가 잠겨 있어 보내지 않았습니다. 설정의 [비밀]에서 잠금을 푼 뒤 다시 하세요."
                : error instanceof RpcError && error.code.startsWith("secrets.")
                  ? messageText(error.code, error.detail)
                  : "비밀을 확인하지 못해 보내지 않았습니다. 다시 시도하세요.",
            );
          return;
        } finally {
          if (active.current === token) read(false);
        }
        if (!current()) return;
        if (!result.ask) {
          const text = instructionOf(draft.text, result.quotes, true);
          if (new TextEncoder().encode(text).length > INPUT_BYTES) {
            tell(QUOTE_REFUSED.tooLong);
            return;
          }
          return { ...draft, content: { ...draft.content, text } };
        }
        const agreed = await new Promise<boolean>((resolve) => {
          token.dismiss = () => resolve(false);
          ask({ task: id, quotes: result.quotes, approve: () => resolve(true) });
        });
        if (!agreed || active.current !== token) return;
        token.dismiss = undefined;
        ask(undefined);
        approved = result.quotes;
      }
    };
    void verify()
      .then(async (checked) => {
        if (!checked || !current()) return;
        sending = true;
        await submit(checked, generation, verify);
      })
      .finally(() => {
        if (active.current === token) cancel();
      });
  };
  return { check, reading, question: question?.task === id ? question : undefined, cancel, error };
}
