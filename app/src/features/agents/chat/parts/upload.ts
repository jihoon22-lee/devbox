import { create } from "zustand";
import { type RpcClient, RpcError } from "../../../../rpc/client";
import type { ChatFeatures, ChatImage } from "../../../../rpc/gen/rpc";
import { messageText } from "../../../../rpc/messages";
import { base64, bytesOf } from "../../../fileBytes";
import { writing } from "../../detail/writing";
import { IMAGE_BYTES, IMAGE_COUNT, PIECE_BYTES } from "../../limits";
import { type AgentTask, isChat } from "../../model";
import { addQuote, QUOTE_REFUSED } from "../../quotes/addQuote";
import type { Feed } from "../feed";
import { fileKind, fileName } from "./fileKind";
import { partsOf, reserveImage, storedParts, useParts, wasDeleted } from "./parts";

export interface Upload {
  image: string;
  name: string;
  size: number;
  sent: number;
  state: "reading" | "sending" | "failed";
  message?: string;
  url: string;
}
interface Pick extends Upload {
  file: File;
  task: AgentTask;
  client: RpcClient;
  features?: ChatFeatures;
  text?: string;
  quoting?: boolean;
  outside?: boolean;
  retry?: boolean;
  unsupported?: boolean;
}
const NONE: Pick[] = [];
export const useFiles = create<Record<string, Pick[]>>(() => ({}));
export const uploadsOf = (task: string) => useFiles.getState()[task] ?? NONE;
export function useUploads(task: string): Upload[] {
  return usePicks(task);
}
export const usePicks = (task: string) => useFiles((state) => state[task] ?? NONE);
interface Job {
  piece?: Promise<unknown>;
  wake?: () => void;
}
const jobs = new Map<string, Job>();
const waiting = new Map<string, () => void>();

function update(task: string, image: string, patch?: Partial<Pick>) {
  const list = uploadsOf(task);
  if (!list.some((row) => row.image === image)) return;
  useFiles.setState({
    [task]: patch
      ? list.map((row) => (row.image === image ? { ...row, ...patch } : row))
      : list.filter((row) => row.image !== image),
  });
}
export function dropUploads(tasks: string[]) {
  for (const task of tasks) {
    waiting.get(task)?.();
    for (const row of uploadsOf(task)) jobs.get(row.image)?.wake?.();
    useFiles.setState({ [task]: [] });
  }
}
export const uploadTasks = () => Object.keys(useFiles.getState()).filter((task) => uploadsOf(task).length);

function finish(task: string, image: string, done?: ChatImage) {
  useParts.getState().change(task, (now) => ({
    ...now,
    pending: now.pending.filter((i) => i.id !== image),
    images: done
      ? now.pending.some((i) => i.id === image)
        ? [...now.images, done]
        : now.images
      : now.images.filter((i) => i.id !== image),
  }));
}
const remove = (client: RpcClient, id: string, image: string) =>
  client
    .call("agents.attachment_remove", { id, image }, { clientRequestId: crypto.randomUUID() })
    .catch(() => undefined);
export function stopUpload(client: RpcClient, task: string, image: string): void {
  const job = jobs.get(image);
  finish(task, image);
  update(task, image);
  if (!uploadsOf(task).length) waiting.get(task)?.();
  job?.wake?.();
  if (job?.piece)
    void job.piece.then(
      () => remove(client, task, image),
      () => remove(client, task, image),
    );
  else void remove(client, task, image);
}

export async function removeUnknown(client: RpcClient, task: string): Promise<void> {
  try {
    const { images } = await client.call("agents.attachments", { id: task });
    const shared = storedParts(task);
    if (!shared || wasDeleted(task)) return;
    const known = new Set([...shared.images, ...shared.pending].map((i) => i.id));
    for (const row of uploadsOf(task)) known.add(row.image);
    await Promise.all(
      images.filter((image) => !known.has(image) && !jobs.has(image)).map((image) => remove(client, task, image)),
    );
  } catch {
    // The next connection asks again.
  }
}

export function imageLimit(images: ChatImage[], more?: number) {
  if (images.length + (more === undefined ? 0 : 1) > IMAGE_COUNT) return "count";
  if (images.reduce((total, i) => total + i.size, more ?? 0) > IMAGE_BYTES) return "size";
}
function waitingLimit(task: string, size: number) {
  const { images, pending } = partsOf(task);
  // Our later picks are waiting their turn and may be text. Count the other window's pending pictures.
  const own = new Set(uploadsOf(task).map((row) => row.image));
  if (images.length + pending.filter((row) => !own.has(row.id)).length >= IMAGE_COUNT) return "count";
  return imageLimit(images, size);
}
export const limitText = (reason: "count" | "size") => messageText("agents.image_refused", { reason });

const hidden = "화면에 없는 그림이 이 대화에 남아 있어 넣지 못했습니다";
const unsupportedFile = "이 파일은 보낼 수 없습니다. 작업 폴더에 두고 @로 가리키세요.";
const preparing = "작업을 준비하는 중이라 아직 그림을 넣을 수 없습니다. 준비가 끝나면 다시 넣으세요.";

async function run(row: Pick) {
  const {
    client,
    task: { id, state },
    image,
    name,
    features,
    file,
    size,
  } = row;
  const job: Job = {};
  jobs.set(image, job);
  const active = () => uploadsOf(id).some((p) => p.image === image);
  const set = (patch: Partial<Pick>) => update(id, image, patch);
  const outside = (patch: Partial<Pick>) => {
    set({ state: "failed", outside: true, ...patch });
  };
  const fail = (message: string) => set({ state: "failed", message, retry: true });
  try {
    const kind = await fileKind(file);
    if (!active()) return;
    if (!kind) return outside({ message: unsupportedFile });
    if ("text" in kind) return outside({ text: kind.text });
    if (state === "preparing") return outside({ message: preparing });
    if (!features?.images) return outside({ unsupported: true });
    const limit = waitingLimit(id, size);
    if (limit) return fail(limitText(limit));
    if (!(await writing(() => active() && reserveImage(id, image, name))))
      return fail("그림을 초안에 저장하지 못했습니다. 저장 공간을 확인한 뒤 다시 시도하세요.");
    const bytes = await bytesOf(file);
    if (!active()) return;
    const url = `data:${kind.mime};base64,${base64(bytes)}`;
    set({ url });
    const hash = await crypto.subtle.digest("SHA-256", bytes);
    const sha256 = Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
    let offset = 0;
    let cleaned = false;
    let clientRequestId = crypto.randomUUID();
    while (active()) {
      set({ state: "sending", sent: offset });
      if (client.state !== "ready") {
        await new Promise<void>((resolve) => {
          const leave = client.onState((state) => {
            if (state === "ready") wake();
          });
          const wake = () => {
            leave();
            job.wake = undefined;
            resolve();
          };
          job.wake = wake;
        });
        continue;
      }
      // Another window may have taken it out while this window was offline.
      useParts.getState().change(id, (now) => now);
      if (!partsOf(id).pending.some((i) => i.id === image)) {
        stopUpload(client, id, image);
        return;
      }
      const data = base64(bytes.subarray(offset, offset + PIECE_BYTES));
      try {
        const piece = client.call(
          "agents.attach",
          { id, image, name, size, sha256, offset, data },
          { clientRequestId },
        );
        job.piece = piece;
        const { received, done } = await piece;
        if (!active()) return;
        if (done) {
          finish(id, image, done);
          // A second window could remove the pending ID while this piece was in flight.
          if (!partsOf(id).images.some((i) => i.id === image)) {
            void remove(client, id, image);
          }
          update(id, image);
          return;
        }
        offset = received;
        clientRequestId = crypto.randomUUID();
      } catch (error) {
        if (!active()) return;
        if (!(error instanceof RpcError)) throw error;
        const { code, detail } = error;
        if (code === "connection_lost") continue;
        clientRequestId = crypto.randomUUID();
        if (code === "agents.image_offset") {
          offset = (detail as { received: number }).received;
          continue;
        }
        if (code === "agents.bad_state") return fail("작업이 준비되지 않아 그림을 넣을 수 없습니다");
        if (code === "agents.image_refused") {
          const { reason } = detail as { reason: string };
          if ((reason === "size" || reason === "count") && !waitingLimit(id, size)) {
            if (cleaned) return fail(hidden);
            cleaned = true;
            await removeUnknown(client, id);
            continue;
          }
        }
        return fail(messageText(code, detail));
      } finally {
        job.piece = undefined;
      }
    }
  } catch {
    fail("파일을 읽지 못했습니다.");
  } finally {
    jobs.delete(image);
  }
}

// A new batch joins the same line, also when another pane picked it.
const running = new Set<string>();
async function drain(task: string) {
  if (running.has(task)) return;
  running.add(task);
  try {
    for (;;) {
      const next = uploadsOf(task).find((row) => row.state === "reading");
      if (!next?.features) return;
      await run(next);
    }
  } finally {
    running.delete(task);
  }
}

/** Keep the original feed alive only until its first capabilities arrive, even if the pane switches tasks. */
export function pickFiles(client: RpcClient, task: AgentTask, feed: Feed, files: File[]) {
  const features = feed.conversation()?.features;
  if (features) return addFiles(client, task, features, files);
  const { id } = task;
  enqueue(client, task, undefined, files);
  if (!uploadsOf(id).length || waiting.has(id)) return;
  const release = feed.retain();
  const ready = () => {
    const features = feed.conversation()?.features;
    if (!features) return;
    waiting.get(id)?.();
    useFiles.setState({ [id]: uploadsOf(id).map((row) => (row.features ? row : { ...row, features })) });
    void drain(id);
  };
  const off = feed.subscribe("conversation", ready);
  waiting.set(id, () => {
    waiting.delete(id);
    off();
    release();
  });
  ready();
}

export function addFiles(client: RpcClient, task: AgentTask, features: ChatFeatures, files: File[]): void {
  enqueue(client, task, features, files);
}

function enqueue(client: RpcClient, task: AgentTask, features: ChatFeatures | undefined, files: File[]) {
  const { id } = task;
  if (!files.length || !isChat(task) || task.state === "closed" || wasDeleted(id)) return;
  const rows: Pick[] = files.map((file) => ({
    client,
    task,
    features,
    file,
    image: crypto.randomUUID(),
    name: fileName(file.name),
    size: file.size,
    sent: 0,
    state: "reading",
    url: "",
  }));
  useFiles.setState({ [id]: [...uploadsOf(id), ...rows] });
  void drain(id);
}

export function retryUpload(task: string, image: string) {
  update(task, image, { state: "reading", sent: 0, message: undefined, retry: false });
  void drain(task);
}

export async function insertText(task: string, image: string) {
  const row = uploadsOf(task).find((row) => row.image === image);
  if (!row?.text || row.quoting) return;
  update(task, image, { quoting: true, message: undefined });
  const answer = await addQuote(row.client, row.task, { source: { kind: "file", path: row.name }, raw: row.text });
  if (answer === "added" || answer === "closed") update(task, image);
  else update(task, image, { quoting: false, message: QUOTE_REFUSED[answer] });
}
