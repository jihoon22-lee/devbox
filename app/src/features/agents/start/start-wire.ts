import { ProjectWire } from "../../projects/test-wire";
import { trustPreview } from "../../projects/trust-fixtures";

type Answer = (params: Record<string, unknown>) => { result: unknown } | { error: unknown };

/** A wire that answers the reads the start dialog makes on its own. */
export class StartWire extends ProjectWire {
  answers: Record<string, Answer> = {
    "agents.started": () => ({ result: null }),
    "projects.prompts": () => ({ result: { items: [] } }),
    "projects.trust_preview": (params) => ({ result: trustPreview(String(params.id), { requiresApproval: false }) }),
    "system.info": () => ({ result: { homeDir: "/home/me" } }),
    "terminal.list": () => ({ result: { rev: "1", items: [] } }),
  };
  override send(frame: Uint8Array) {
    super.send(frame);
    const message = this.sent.at(-1)!;
    const answer = this.answers[String(message.method)];
    if (answer)
      queueMicrotask(() =>
        this.deliver({ type: "response", id: message.id, ...answer(message.params as Record<string, unknown>) }),
      );
  }
  starts() {
    return this.requests("agents.start").map((message) => message.params as Record<string, unknown>);
  }
}
