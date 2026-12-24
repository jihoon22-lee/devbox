import { act, waitFor } from "@testing-library/react";
import { useToasts } from "../../ui";
import { ProjectWire } from "../projects/test-wire";

/** Answers the folder methods by hand, so a test decides what each request gets. */
export class FolderWire extends ProjectWire {
  /** Set before a reconnect to stand for a restarted daemon. */
  daemonId?: string;
  override deliver(message: unknown) {
    const welcome = this.daemonId && (message as { type?: string }).type === "welcome";
    super.deliver(welcome ? { ...(message as object), daemonId: this.daemonId } : message);
  }
  /** React Query tells its observers on a timer: wait for it, so the screen shows the answer. */
  private async settle(message: unknown) {
    await act(async () => {
      this.deliver(message);
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
  }
  async sends(method: string, count = 1) {
    await waitFor(() => expect(this.requests(method)).toHaveLength(count));
    return this.request(method, -1);
  }
  async answer(method: string, result: unknown, count = 1) {
    const { id } = await this.sends(method, count);
    await this.settle({ type: "response", id, result });
  }
  async refuse(method: string, code: string, index = -1, detail?: unknown) {
    const { id } = this.request(method, index);
    await this.settle({ type: "response", id, error: { code, detail } });
  }
}

export const view = (id: string, path = "/home/u/notes", git = true) => ({ id, path, git });
export const page = (...entries: [name: string, kind: "file" | "directory" | "symlink"][]) => ({
  entries: entries.map(([name, kind]) => ({ name, kind })),
  nextCursor: null,
});
export const file = (text: string | null, unreadable: string | null = null) => ({
  text,
  size: text?.length ?? 0,
  unreadable,
});
export const toastTitles = () => useToasts.getState().items.map((toast) => toast.title);
