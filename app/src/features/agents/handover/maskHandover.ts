import type { RpcClient } from "../../../rpc/client";
import { numbered } from "../chat/unseen";
import { MASK_BYTES } from "../limits";
import type { HandoverFacts } from "./collect";
import { bytes, CHECK_NAME_BYTES, handoverText } from "./compose";

export async function maskHandover(
  client: RpcClient,
  facts: HandoverFacts,
  chosen: number[],
  left: string,
  current: () => boolean,
) {
  let count = 0;
  const mask = async (text: string, section: string) => {
    if (!text) return "";
    if (!current()) throw new Error("cancelled");
    if (bytes(text) > MASK_BYTES) return `(${section} 제외 · 비밀을 확인할 수 있는 256 KiB를 넘었습니다)`;
    const result = await client.call("secrets.mask", { text });
    count += result.count;
    return result.text;
  };
  const goal = await mask(facts.goal, "목표");
  const answers: HandoverFacts["answers"] = [];
  for (const { position, text } of facts.answers) {
    if (chosen.includes(position)) answers.push({ position, text: await mask(text, `답 ${position}`) });
  }
  const checks: HandoverFacts["checks"] = facts.checks ? [] : null;
  for (const check of facts.checks ?? []) {
    // Short names and whole paths pass through the final mask without any cut.
    const name = bytes(numbered(check.name)) > CHECK_NAME_BYTES ? await mask(check.name, "검증 이름") : check.name;
    checks?.push({ ...check, name });
  }
  const text = handoverText({ ...facts, goal, answers, checks }, chosen, await mask(left, "남은 문제")).trimEnd();
  if (!current()) throw new Error("cancelled");
  const result = await client.call("secrets.mask", { text });
  // Text and whole answers beyond the shared limit never reach the form.
  // Count complete daemon markers only, capped by the matches reported by the daemon.
  const visible = result.text.split("[REDACTED]").length - 1;
  return { text: result.text, count: Math.min(visible, count + result.count) };
}
