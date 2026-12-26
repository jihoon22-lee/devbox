import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { RpcError } from "../../rpc/client";
import type { Attached, AttachImage } from "../../rpc/gen/rpc";
import { messageText } from "../../rpc/messages";
import { whenQuiet } from "../documents/composition";
import { held } from "./editor/held";
import { placed } from "./editor/touch";
import { linkChange } from "./subPage";

/** The daemon's attachment limit (`notes.attach`); larger images are refused before any call. */
export const MAX_IMAGE_BYTES = 2 * 1024 * 1024;

export interface PasteDeps {
  notePath: string;
  attach(params: AttachImage): Promise<Attached>;
  onError(message: string): void;
  /** Whether this view still owns the original editable note. */
  stillCurrent?(view: EditorView): boolean;
}

function base64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000)
    binary += String.fromCharCode(...bytes.subarray(i, Math.min(bytes.length, i + 0x8000)));
  return btoa(binary);
}

/** `Blob.arrayBuffer` where available, `FileReader` otherwise (older WebViews, jsdom). */
function bytesOf(blob: Blob): Promise<Uint8Array> {
  if (typeof blob.arrayBuffer === "function") return blob.arrayBuffer().then((buffer) => new Uint8Array(buffer));
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
    reader.onerror = () => reject(reader.error);
    reader.readAsArrayBuffer(blob);
  });
}

/**
 * Saves a pasted image with `notes.attach` and writes its Markdown where a link would go, by default at
 * the cursor (one user edit, after a composition). Selected text stays, with the image behind it.
 */
export async function pasteImage(view: EditorView, file: Blob & { name?: string }, deps: PasteDeps): Promise<void> {
  if (file.size > MAX_IMAGE_BYTES) {
    deps.onError("이미지가 2 MiB를 넘어 붙여 넣지 않았습니다.");
    return;
  }
  const subtype = file.type.split("/")[1]?.replace(/[^a-z0-9]/gi, "") || "png";
  const name = file.name?.trim() || `image.${subtype}`;
  const editable = () =>
    !view.state.readOnly && view.state.facet(EditorView.editable) && (deps.stillCurrent?.(view) ?? true);
  let attached: Attached;
  try {
    const bytes = await bytesOf(file);
    if (!editable()) {
      deps.onError("원래 노트를 편집할 수 없어 이미지를 첨부하지 않았습니다.");
      return;
    }
    attached = await deps.attach({ notePath: deps.notePath, name, data: base64(bytes) });
  } catch (error) {
    deps.onError(
      error instanceof RpcError
        ? messageText(error.code, error.detail, error.diagnosticId)
        : "이미지를 첨부하지 못했습니다.",
    );
    return;
  }
  const refuse = () => deps.onError(`이미지는 ${attached.path}에 저장했지만 원래 노트에 링크를 넣지 않았습니다.`);
  const insert = () => {
    if (!editable()) return refuse();
    const { state } = view;
    const changes = state.changes(linkChange(state, attached.markdown));
    view.dispatch({
      changes,
      // Behind the image when it went in at the cursor. Else the cursor stays where it is.
      selection: state.field(held, false) ? undefined : { anchor: changes.mapPos(state.selection.main.to, 1) },
      // Told apart from pasted text, which needs room in front of some blocks.
      userEvent: "input.paste.picture",
    });
  };
  whenQuiet(view, insert, refuse);
}

/** Paste handler for the note editor: takes the first image of the clipboard, if any. */
export function imagePaste(deps: () => PasteDeps | null): Extension {
  // `placed` in every view of the note: with no cursor placed the picture goes to the end.
  const paste = EditorView.domEventHandlers({
    paste(event, view) {
      const file = [...(event.clipboardData?.files ?? [])].find((item) => item.type.startsWith("image/"));
      const current = deps();
      if (!file || !current || view.state.readOnly) return false;
      event.preventDefault();
      void pasteImage(view, file, current);
      return true;
    },
  });
  return [placed, paste];
}
