import { useLayoutEffect, useRef, useState } from "react";
import type { RpcClient } from "../../../rpc/client";
import type { ContextSource } from "../../../rpc/gen/rpc";
import { useRpcSession } from "../../../rpc/RpcProvider";
import { mainWindow } from "../../../shell/mainWindow";
import { openMain } from "../../../shell/openMain";
import { useToasts } from "../../../ui";
import { composing } from "../../../workbench/input";
import { openTarget } from "../../../workbench/open";
import { partsOf, wasDeleted } from "../chat/parts/parts";
import { appendQuote, checkedDraft } from "../detail/drafts";
import { writing } from "../detail/writing";
import { INPUT_BYTES } from "../limits";
import { isChat } from "../model";
import { bytesOf } from "../quotes/quote";
import { attachReferences } from "./attachments";
import { formatInstruction } from "./model";
import { useReferenceReview } from "./useReferenceReview";

export function goToTask(id: string) {
  if (mainWindow()) openTarget({ kind: "agent", id });
  else openMain({ agent: id });
}

async function destination(client: RpcClient, id: string) {
  const task = await client.call("agents.get", { id });
  if (task.id !== id || task.state === "closed" || wasDeleted(id)) throw new Error("closed");
  const chat = isChat(task) ? await client.call("agents.conversation", { id }) : undefined;
  if (chat && chat.id !== id) throw new Error("changed");
  return {
    tool: task.profile,
    place: task.workdir,
    projectId: task.projectId,
    model: chat?.reported.model ?? chat?.chosen.model,
    permission:
      chat?.reported.permission?.detail ||
      chat?.reported.permission?.value ||
      chat?.chosen.permission ||
      "도구 설정대로",
    generation: chat?.generation,
    settings: chat?.settingsVersion,
    mode: task.mode,
  };
}

export function useAppend(sources: ContextSource[], close: () => void) {
  const { client } = useRpcSession();
  const review = useReferenceReview();
  const key = JSON.stringify(sources);
  const current = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    current.current = key;
    return () => {
      current.current = undefined;
    };
  }, [key]);
  const [busy, setBusy] = useState(false);
  const [error, fail] = useState("");
  const pending = useRef(false);
  const add = async (id: string) => {
    if (pending.current || composing() || !sources.length) return;
    const session = client.welcomeCount;
    const valid = () =>
      current.current === key && client.state === "ready" && session === client.welcomeCount && !composing();
    pending.current = true;
    setBusy(true);
    fail("");
    try {
      const before = checkedDraft(id);
      if (before === undefined) throw new Error("unreadable");
      const target = await destination(client, id);
      const context = { kind: "new" as const, sources };
      const text = formatInstruction("", context);
      if (!valid() || !(await review.check({ target, text, context, draft: true }))) return;
      if (!valid() || JSON.stringify(await destination(client, id)) !== JSON.stringify(target))
        throw new Error("changed");
      const result = await writing(() => {
        if (!valid() || wasDeleted(id) || checkedDraft(id) !== before) return "changed";
        if (target.mode === "chat") return attachReferences(id, sources, before);
        return appendQuote(id, text, (next) => bytesOf(next, partsOf(id).quotes) <= INPUT_BYTES);
      });
      if (result !== "added") {
        fail(
          result === "full"
            ? "한 지시에 담을 수 있는 인용은 최대 20개입니다."
            : result === "tooLong"
              ? "기존 초안과 합쳐 64 KiB 이내로 줄이세요."
              : "작업이나 초안이 달라졌습니다. 다시 읽고 추가하세요.",
        );
        return;
      }
      if (!valid()) return;
      close();
      goToTask(id);
      useToasts.getState().push({ tone: "info", title: "초안에 선택한 자료를 추가했습니다. 전송은 직접 하세요." });
    } catch {
      fail("작업과 저장된 초안을 확인하지 못했습니다. 다시 선택하세요.");
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  return { busy, error, add, dialog: review.dialog };
}
