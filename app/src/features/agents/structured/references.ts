import type { RpcClient } from "../../../rpc/client";
import { mainWindow } from "../../../shell/mainWindow";
import { openMain } from "../../../shell/openMain";
import { openTarget } from "../../../workbench/open";
import type { TaskFiles } from "../chat/taskFiles";
import type { DraftTarget } from "./draft";
import type { Reference } from "./SurfaceView";

// Never let a card supply a window target or a URI. Resolve only the reference the reader chose.
export async function openReference(
  client: RpcClient,
  files: TaskFiles,
  target: DraftTarget | undefined,
  ref: Reference,
  current: () => boolean,
) {
  const welcome = client.welcomeCount;
  const valid = () => current() && client.state === "ready" && welcome === client.welcomeCount;
  const id = ref.value;
  if (!valid()) return false;
  if (ref.target === "file") {
    if (!target || files.inside(id) !== id) return false;
    const view = await client.call("folders.open", { task: target.id });
    if (!valid() || view.path !== target.workdir) return false;
    const file = await client.call("folders.read", { view: view.id, path: id });
    if (!valid() || file.text === null || file.unreadable || (ref.line && ref.line > file.text.split("\n").length))
      return false;
    return files.open(id, ref.line) !== false;
  }
  if (ref.target === "task") {
    const task = await client.call("agents.get", { id });
    if (!valid() || task.id !== id) return false;
    if (mainWindow()) return openTarget({ kind: "agent", id });
    openMain({ agent: id });
  } else {
    const detail = await client.call("runtime.get", { runId: id });
    if (!valid() || detail.run.id !== id) return false;
    if (mainWindow()) return openTarget({ kind: "run", id });
    openMain({ run: id });
  }
  return true;
}
