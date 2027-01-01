import type { AgUiReplay } from "../../rpc/gen/rpc";

type Frame = Record<string, unknown>;
type Step = { label: string; text: string };
export type Recording = { steps: Step[]; json: string; comparable: string };
const MAX_STEPS = 256;
const MAX_BYTES = 512 * 1024;

function frame(raw: string): Frame {
  const value: unknown = JSON.parse(raw);
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("Invalid local event");
  return value as Frame;
}

function field(event: Frame, key: string): string {
  const value = event[key];
  if (typeof value !== "string") throw new Error("Missing local event field");
  return value;
}

// Decode only the daemon's local replay subset. A partial stream, mismatched
// run or unpaired call must never look complete or become downloadable.
export function recording(source: AgUiReplay): Recording | undefined {
  try {
    const { threadId, runId, events } = source;
    if (!threadId || !runId || !Array.isArray(events) || events.length < 3 || events.length > MAX_STEPS * 3 + 2) return;
    let remaining = MAX_BYTES;
    const frames = events.map((raw) => {
      if (typeof raw !== "string" || (remaining -= raw.length + 1) < 0) throw new Error("Invalid local replay length");
      return frame(raw);
    });
    const first = frames[0]!;
    const end = frames.at(-1)!;
    if (first.type !== "RUN_STARTED" || end.type !== "RUN_FINISHED") return;
    for (const edge of [first, end]) {
      if (field(edge, "threadId") !== threadId || field(edge, "runId") !== runId) return;
    }
    if (
      end.outcome !== undefined &&
      (!end.outcome || typeof end.outcome !== "object" || !("type" in end.outcome) || end.outcome.type !== "success")
    )
      return;
    const steps: Step[] = [];
    const calls = new Set<string>();
    const ids = new Set<string>();
    for (let i = 1; i < frames.length - 1; i++) {
      const event = frames[i]!;
      if (event.type === "TEXT_MESSAGE_START" || event.type === "TOOL_CALL_START") {
        const tool = event.type === "TOOL_CALL_START";
        const key = tool ? "toolCallId" : "messageId";
        const id = field(event, key);
        if (!id || ids.has(id)) return;
        ids.add(id);
        const part = tool ? "TOOL_CALL_ARGS" : "TEXT_MESSAGE_CONTENT";
        const stop = tool ? "TOOL_CALL_END" : "TEXT_MESSAGE_END";
        let text = "";
        while (frames[i + 1]?.type === part) {
          const next = frames[++i]!;
          if (next[key] !== id) return;
          text += field(next, "delta");
        }
        const last = frames[++i];
        if (last?.type !== stop || last[key] !== id) return;
        if (tool) {
          calls.add(id);
          steps.push({ label: "도구 호출", text: field(event, "toolCallName") });
        } else {
          if (event.role !== "assistant" && event.role !== "user" && event.role !== "system") return;
          steps.push({ label: event.role === "user" ? "지시" : event.role === "assistant" ? "답변" : "안내", text });
        }
      } else if (event.type === "TOOL_CALL_RESULT") {
        const id = field(event, "messageId");
        if (!id || ids.has(id) || !calls.delete(field(event, "toolCallId"))) return;
        ids.add(id);
        steps.push({ label: "도구 결과", text: field(event, "content") });
      } else if (event.type === "CUSTOM") {
        if (!field(event, "name")) return;
        steps.push({ label: "진행 상황", text: field(event, "value") });
      } else return;
      if (steps.length > MAX_STEPS) return;
    }
    if (calls.size || !steps.length) return;
    const json = "[\n" + events.join(",\n") + "\n]\n";
    if (new TextEncoder().encode(json).length > MAX_BYTES + events.length + 4) return;
    // Each local read assigns new synthetic IDs on the two run boundaries.
    // Compare every other field and keep each interior event byte-for-byte.
    const comparable = events.slice();
    comparable[0] = JSON.stringify({ ...first, threadId: "", runId: "" });
    comparable[events.length - 1] = JSON.stringify({ ...end, threadId: "", runId: "" });
    return { steps, json, comparable: JSON.stringify(comparable) };
  } catch {
    return;
  }
}
