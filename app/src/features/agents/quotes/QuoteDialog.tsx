import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { MaskedText } from "../../../rpc/gen/rpc";
import { useRpcQuery } from "../../../rpc/query";
import { useRpc, useRpcSession } from "../../../rpc/RpcProvider";
import { Button, Dialog } from "../../../ui";
import { composing } from "../../../workbench/input";
import { targetsIn } from "../../../workbench/layout";
import { usePane } from "../../../workbench/pane";
import { useWorkbench } from "../../../workbench/store";
import s from "../chat/parts/Parts.module.css";
import { shown } from "../chat/unseen";
import { CollectButton } from "../context/ContextButton";
import { asReference, capture, fromQuote } from "../context/sources";
import { holdUser } from "../detail/holdUser";
import { useQuoteInsertion } from "../detail/quotes";
import type { AgentTask } from "../model";
import { addQuote, prepareQuote, putQuote, QUOTE_REFUSED, type QuoteAnswer } from "./addQuote";
import { type Quote, type QuoteSource, sourceText } from "./quote";

type Picked = { source: QuoteSource; raw: string } | { source: QuoteSource; masked: MaskedText };
const refused = (answer: Exclude<QuoteAnswer, "added">) =>
  answer === "closed" ? "종료한 작업에는 인용할 수 없습니다." : QUOTE_REFUSED[answer];
export function QuoteDialog(props: Picked & { onClose(): void }): ReactNode {
  const { client, state } = useRpcSession();
  const list = useRpcQuery("agents.list", { includeClosedHours: 24 });
  const tasks = list.data?.items.filter((task) => task.state !== "closed") ?? [];
  const counts = new Map<string, number>();
  const labels = tasks.map((task) => {
    const name = `${shown(task.title)} · ${shown(task.workdir)}`;
    counts.set(name, (counts.get(name) ?? 0) + 1);
    return name;
  });
  const [initial] = useState(() => {
    const { layout } = useWorkbench.getState();
    const current = layout.tabs.find((tab) => tab.id === layout.active);
    const agents = current ? targetsIn(current.root).filter((target) => target.kind === "agent") : [];
    return agents.length === 1 ? agents[0]?.id : undefined;
  });
  const [choice, choose] = useState(initial);
  const target = tasks.find((t) => t.id === choice);
  const [version, retry] = useState(0);
  const [message, tell] = useState("");
  const [preview, setPreview] = useState<{ key: string; result: Awaited<ReturnType<typeof prepareQuote>> }>();
  const { source, onClose } = props;
  const raw = "raw" in props ? props.raw : undefined;
  const masked = "masked" in props ? props.masked : undefined;
  const connection = client.welcomeCount;
  const key = JSON.stringify([connection, version, source, raw, masked]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: key captures the complete selection by value.
  useEffect(() => {
    setPreview(undefined);
    if (state !== "ready") return;
    let live = true;
    void prepareQuote(client, masked ? { source, masked } : { source, raw: raw ?? "" }, true).then((result) => {
      if (live) setPreview({ key, result });
    });
    return () => {
      live = false;
    };
  }, [client, key, state]);
  const result = state === "ready" && preview?.key === key ? preview.result : undefined;
  const quote = typeof result === "object" ? result : undefined;
  const { busy, close, insert } = useQuoteInsertion(target, quote, onClose);
  const why = list.error
    ? "작업을 불러오지 못했습니다."
    : !list.data
      ? "작업을 불러오는 중…"
      : !tasks.length
        ? "열린 작업이 없습니다."
        : !target
          ? "받을 작업을 고르세요."
          : "";
  const add = async () => {
    if (!quote || why || composing()) return;
    const inserted = await insert((task) => putQuote(task, quote));
    if (!inserted) return;
    if (inserted.answer === "added") close();
    else tell(refused(inserted.answer));
  };
  return (
    <Dialog
      open
      title="대화에 인용"
      onOpenChange={(open) => {
        if (!open && !composing()) close();
      }}
      footer={
        <>
          <Button onClick={close}>취소</Button>
          {quote && (
            <CollectButton disabled={busy} read={(client) => capture(client, fromQuote(quote))} after={close} />
          )}
          <Button variant="primary" aria-disabled={busy || !!why || !quote} onClick={() => void add()}>
            초안에 넣기
          </Button>
        </>
      }
    >
      {quote && (
        <>
          <strong>{sourceText(quote.source)}</strong>
          <QuoteBody quote={quote} />
        </>
      )}
      {!result && <p role="status">{state === "ready" ? "비밀을 확인하는 중…" : "연결을 기다리는 중…"}</p>}
      {typeof result === "string" && (
        <p role="alert">
          {refused(result)} <Button onClick={() => retry(version + 1)}>다시 시도</Button>
        </p>
      )}
      <label>
        받을 작업
        <select
          disabled={busy}
          value={target?.id ?? ""}
          onChange={(event) => {
            choose(event.target.value);
            tell("");
          }}
        >
          <option value="">작업 선택</option>
          {tasks.map((task, index) => (
            <option key={task.id} value={task.id}>
              {labels[index]}
              {counts.get(labels[index]!) !== 1 && " · " + shown(task.id)}
            </option>
          ))}
        </select>
      </label>
      {why && (
        <p>
          {why} {list.error && <Button onClick={() => void list.refetch()}>다시 시도</Button>}
        </p>
      )}
      {message && <p role="alert">{message}</p>}
    </Dialog>
  );
}
export function QuoteBody({ quote }: { quote: Quote }) {
  return (
    <>
      <pre className={s.quote}>{quote.text.split("\n").map(shown).join("\n")}</pre>
      {!!quote.masked && <span>비밀 {quote.masked}곳을 가렸습니다</span>}
    </>
  );
}

/** In a task the destination is fixed. Only an independent folder needs the picker. */
export function QuoteButton({
  task,
  source,
  raw,
  onQuote,
  onAdded,
  replaceId,
  stale,
}: {
  task?: AgentTask;
  source: QuoteSource;
  raw: string;
  onQuote?(): void;
  onAdded?(): void;
  replaceId?: string;
  stale?: boolean;
}) {
  const client = useRpc();
  const { key } = usePane();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [answer, setAnswer] = useState<QuoteAnswer>();
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  if (task?.state === "closed" || !raw.trim()) return null;
  const press = async () => {
    if (busy || stale || composing()) return;
    if (!task) return setOpen(true);
    const here = holdUser(key);
    setBusy(true);
    setAnswer(undefined);
    const result = await addQuote(
      client,
      task,
      { source, raw },
      replaceId ? { id: replaceId, active: () => mounted.current } : undefined,
    );
    setBusy(false);
    setAnswer(result);
    if (result === "added" && mounted.current) {
      onAdded?.();
      if (here()) onQuote?.();
    }
  };
  return (
    <>
      <Button size="sm" aria-disabled={busy || stale || undefined} onClick={() => void press()}>
        {busy
          ? "비밀을 확인하는 중…"
          : answer && answer !== "added"
            ? "다시 시도"
            : task
              ? "지시에 인용"
              : "대화에 인용"}
      </Button>
      {task && !replaceId && (
        <CollectButton
          disabled={!!stale || busy}
          read={(client) => asReference(client, { source, raw }, task.projectId ?? undefined)}
        />
      )}
      {answer && answer !== "added" && <span role="alert">{refused(answer)}</span>}
      {answer === "added" && <span role="status">초안에 넣었습니다.</span>}
      {open && <QuoteDialog source={source} raw={raw} onClose={() => setOpen(false)} />}
    </>
  );
}
