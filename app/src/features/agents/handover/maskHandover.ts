import type { RpcClient } from "../../../rpc/client";
import { numbered } from "../chat/unseen";
import type { HandoverFacts } from "./collect";
import { ANSWER_BYTES, bytes, CHECK_NAME_BYTES, handoverText, NOTE_BYTES } from "./compose";

// Keep the rest of a secret that starts just before a section's byte limit.
function withContext(text: string, limit: number) {
  const buffer = new Uint8Array(limit + 4096);
  const { read } = new TextEncoder().encodeInto(text, buffer);
  return text.slice(0, read);
}

export async function maskHandover(
  client: RpcClient,
  facts: HandoverFacts,
  chosen: number[],
  left: string,
  current: () => boolean,
) {
  let count = 0;
  const mask = async (text: string, limit: number) => {
    if (!text) return "";
    if (!current()) throw new Error("cancelled");
    const result = await client.call("secrets.mask", { text: withContext(text, limit) });
    count += result.count;
    return result.text;
  };
  const goal = await mask(facts.goal, NOTE_BYTES);
  const answers: HandoverFacts["answers"] = [];
  for (const { position, text } of facts.answers) {
    if (chosen.includes(position)) answers.push({ position, text: await mask(text, ANSWER_BYTES) });
  }
  const checks: HandoverFacts["checks"] = facts.checks ? [] : null;
  for (const check of facts.checks ?? []) {
    // Short names and whole paths pass through the final mask without any cut.
    const name = bytes(numbered(check.name)) > CHECK_NAME_BYTES ? await mask(check.name, CHECK_NAME_BYTES) : check.name;
    checks?.push({ ...check, name });
  }
  const text = handoverText({ ...facts, goal, answers, checks }, chosen, await mask(left, NOTE_BYTES)).trimEnd();
  if (!current()) throw new Error("cancelled");
  const result = await client.call("secrets.mask", { text });
  return { text: result.text, count: count + result.count };
}
