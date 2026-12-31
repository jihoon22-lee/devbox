import { type RpcClient, RpcError } from "../../rpc/client";
import type { RenderedNote } from "../../rpc/gen/rpc";

export interface PictureState {
  token?: string;
  legacy?: boolean;
}
type Reply = { rendered: RenderedNote; pictures?: PictureState };

/** Only an unchanged large reading view can ask about its pictures in isolation.
 * Every fallback is a query of the same in-memory buffer, which can be unsaved. */
export async function readNote(
  client: RpcClient,
  path: string,
  text: string,
  signal: AbortSignal,
  pictures: boolean,
  previous: PictureState | undefined,
  current: () => boolean,
): Promise<Reply | "current" | undefined> {
  let legacy = previous?.legacy;
  if (pictures && previous?.token) {
    try {
      const check = await client.call("notes.images_current", { path, token: previous.token }, { signal });
      if (!current()) return;
      if (check.current) return "current";
    } catch (error) {
      if (!(error instanceof RpcError && (error.code === "method_not_found" || error.code === "invalid_params")))
        throw error;
      if (!current()) return;
      legacy = true;
    }
  }
  if (pictures && !legacy) {
    try {
      const rendered = await client.call("notes.render", { path, text, checkImages: true }, { signal });
      return { rendered, pictures: { token: rendered.imageToken } };
    } catch (error) {
      // A strict older daemon rejects unknown fields before rendering.
      if (!(error instanceof RpcError && error.code === "invalid_params")) throw error;
      if (!current()) return;
      legacy = true;
    }
  }
  const rendered = await client.call("notes.render", { path, text }, { signal });
  return { rendered, pictures: legacy ? { legacy } : undefined };
}
