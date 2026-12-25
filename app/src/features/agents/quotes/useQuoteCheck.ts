import { useLayoutEffect, useRef, useState } from "react";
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
import { checkQuotes } from "./checkQuotes";
import { canChange, instructionOf, type Quote } from "./quote";

type Action = SendHow | { stop: string };
interface Review {
  task: string;
  quotes: Quote[];
  approve(): void;
}
export function useQuoteCheck(feed: Feed, uncertain: boolean) {
  const { id } = feed;
  const client = useRpc();
  const [reading, read] = useState(false);
  const [question, ask] = useState<Review>();
  const [error, tell] = useState<string>();
  const active = useRef<symbol>(undefined);
  const latest = useRef(uncertain);
  latest.current = uncertain;
  // biome-ignore lint/correctness/useExhaustiveDependencies: A new feed cancels the previous task’s press.
  useLayoutEffect(() => {
    read(false);
    ask(undefined);
    tell(undefined);
    return () => {
      active.current = undefined;
    };
  }, [feed]);
  const cancel = () => {
    active.current = undefined;
    read(false);
    ask(undefined);
  };
  const check = (how: Action, submit: (draft: Outgoing, generation: number) => void) => {
    if (active.current || !written(id) || useSending.getState().keys[id] || client.state !== "ready") return;
    const generation = feed.conversation()?.generation;
    if (generation === undefined) return;
    const picked = partsOf(id);
    const files = uploadsOf(id);
    const draft = outgoing(id);
    const joining = typeof how === "object";
    const command = draft.content.type === "command";
    const valid = () => {
      if (client.state !== "ready" || useSending.getState().keys[id] || feed.conversation()?.generation !== generation)
        return false;
      if (!latest.current && unknownRequests(id).some((key) => ["reading", "unsure"].includes(feed.gone(key))))
        return false;
      if (!canPost(id, command, joining) || (joining && "steer" in how && command)) return false;
      return partsOf(id) === picked && uploadsOf(id) === files && draftOf(id).version === draft.version;
    };
    if (!valid()) return;
    tell(undefined);
    if (!picked.quotes.some((q) => canChange(q.source))) return submit(draft, generation);
    const token = Symbol();
    active.current = token;
    read(true);
    const current = () =>
      valid() &&
      !composing() &&
      !composingDrafts.has(id) &&
      (!joining || feed.conversation()?.turn?.id === ("stop" in how ? how.stop : how.steer));
    void checkQuotes(client, picked.quotes).then((quotes) => {
      if (active.current !== token) return;
      read(false);
      if (!current()) return cancel();
      const approve = () => {
        if (active.current !== token) return;
        cancel();
        if (!current() || draft.content.type !== "text") return;
        const text = instructionOf(draft.text, quotes, true);
        if (new TextEncoder().encode(text).length > INPUT_BYTES) return tell(QUOTE_REFUSED.tooLong);
        submit({ ...draft, content: { ...draft.content, text } }, generation);
      };
      if (quotes.some((q) => q.changed)) ask({ task: id, quotes, approve });
      else approve();
    });
  };
  return { check, reading, question: question?.task === id ? question : undefined, cancel, error };
}
