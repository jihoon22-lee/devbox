import { create } from "zustand";
import { composing } from "../documents/compositionState";
import { activeEditors, editsFor } from "../documents/editorStates";
import { useDocuments } from "../documents/store";
import { type DevboxLink, devboxLinkText } from "./devboxLinks";
import { linkPlacement, whyNoSubPage } from "./subPage";
import { READ_ONLY } from "./whyLocked";

/** Something of Devbox a note can link to: its name, and what tells it from others of that name. */
export interface Related {
  link: DevboxLink;
  name: string;
  detail: string;
}

/** The palette asks the screen of the note `path` for the dialog. */
export const useRelatedAsk = create<{ path?: string }>(() => ({}));
export const askRelated = (path: string) => useRelatedAsk.setState({ path });

/**
 * Puts the link at the cursor the document has now, as one step of its own for the undo. Answers why it
 * could not, and then nothing changed.
 */
export function insertRelated(docId: string, item: Related): string | undefined {
  const doc = useDocuments.getState().docs[docId];
  if (!doc) return "창을 연 노트가 그사이 닫혔습니다.";
  const reason = whyNoSubPage(doc.key.path);
  if (reason) return reason;
  const view = activeEditors.get(docId);
  const linkChange = view?.state.facet(linkPlacement);
  if (!view || !linkChange || view.state.readOnly) return READ_ONLY;
  if (composing(view)) return "글자를 입력하는 중입니다. 입력을 마친 뒤 다시 고르세요.";
  const { isolateHistory } = editsFor(view.state);
  const change = view.state.update({
    changes: linkChange(view.state, devboxLinkText(item.link, item.name)),
    annotations: isolateHistory.of("full"),
  });
  if (!change.docChanged) return "노트 본문에서 다른 위치를 선택해 주세요.";
  view.dispatch(change);
  return undefined;
}
