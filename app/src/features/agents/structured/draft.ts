import type { RpcClient } from "../../../rpc/client";
import { composing } from "../../../workbench/input";
import { partsOf, wasDeleted } from "../chat/parts/parts";
import { HIDDEN } from "../chat/unseen";
import { appendQuote, checkedDraft, composingDrafts, draftOf, useSending } from "../detail/drafts";
import { writing } from "../detail/writing";
import { INPUT_BYTES, MASK_BYTES } from "../limits";
import { maskSeparator } from "../quotes/addQuote";
import { bytesOf } from "../quotes/quote";

export interface DraftTarget {
  id: string;
  generation: number;
  workdir: string;
}

function checkLocal(id: string) {
  if (composing() || composingDrafts.has(id) || useSending.getState().keys[id] || wasDeleted(id))
    throw new Error("busy");
  const before = checkedDraft(id);
  if (before === undefined) throw new Error("storage");
  return { before, revision: draftOf(id).version };
}

// These strings came exclusively from selectionText. Mask the original values before
// JSON escaping can break a match, then verify the final visible text as one instruction.
async function maskReply(client: RpcClient, selected: string) {
  const strings: string[] = [];
  JSON.parse(selected, (_key, value: unknown) => {
    if (typeof value === "string") strings.push(value);
    return value;
  });
  const separator = maskSeparator();
  const text = strings.join(separator);
  if (strings.length === 0 || bytesOf(text, []) > MASK_BYTES) throw new Error("size");
  const raw = await client.call("secrets.mask", { text });
  const parts = raw.text.split(separator);
  if (parts.length !== strings.length) throw new Error("mask");
  let at = 0;
  const value = JSON.parse(selected, (_key, v: unknown) => (typeof v === "string" ? parts[at++] : v));
  const visible = JSON.stringify(value, null, 2).replace(HIDDEN, (char) =>
    char
      .split("")
      .map((unit) => "\\u" + unit.charCodeAt(0).toString(16).padStart(4, "0"))
      .join(""),
  );
  if (bytesOf(visible, []) > MASK_BYTES) throw new Error("size");
  const checked = await client.call("secrets.mask", { text: visible });
  return { text: checked.text, count: checked.count + raw.count };
}

export async function previewDraft(client: RpcClient, target: DraftTarget, selected: string) {
  const { id, generation, workdir } = target;
  const welcome = client.welcomeCount;
  const local = checkLocal(id);
  if (client.state !== "ready" || !selected.trim() || bytesOf(selected, []) > MASK_BYTES)
    throw new Error("unavailable");
  const task = await client.call("agents.get", { id });
  if (
    task.id !== id ||
    task.workdir !== workdir ||
    task.state === "closed" ||
    task.mode !== "chat" ||
    task.chat?.generation !== generation
  )
    throw new Error("changed");
  const chat = await client.call("agents.conversation", { id });
  if (chat.id !== id || chat.generation !== generation) throw new Error("changed");
  const masked = await maskReply(client, selected);
  if (!masked.text.trim() || client.state !== "ready" || client.welcomeCount !== welcome) throw new Error("changed");
  if (bytesOf(masked.text, partsOf(id).quotes) > INPUT_BYTES) throw new Error("tooLong");
  return {
    ...local,
    welcome,
    target,
    profile: task.profile,
    title: task.title,
    project: task.projectId,
    model: chat.reported.model ?? chat.chosen.model,
    permission:
      chat.reported.permission?.detail || chat.reported.permission?.value || chat.chosen.permission || "도구 설정대로",
    settings: chat.settingsVersion,
    text: masked.text,
    count: masked.count,
  };
}

export type Preview = Awaited<ReturnType<typeof previewDraft>>;

// The preview never grants send authority. Only append the exact masked text after the final read.
export async function confirmDraft(client: RpcClient, preview: Preview, selected: string, current: () => boolean) {
  const now = await previewDraft(client, preview.target, selected);
  if (!current() || JSON.stringify(preview) !== JSON.stringify(now)) return "changed";
  return writing(() => {
    const { id } = preview.target;
    if (!current() || client.state !== "ready" || client.welcomeCount !== preview.welcome) return "changed";
    const local = checkLocal(id);
    if (local.before !== preview.before || local.revision !== preview.revision) return "changed";
    return appendQuote(id, preview.text, (next) => bytesOf(next, partsOf(id).quotes) <= INPUT_BYTES);
  });
}
