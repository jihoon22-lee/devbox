import { openSearchPanel, SearchQuery, setSearchQuery } from "@codemirror/search";
import { EditorSelection, type Text, Transaction } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import type { NoteFound } from "../../rpc/gen/rpc";
import { interrupted } from "../../workbench/open";
import { rowNote } from "./editor/drawn/properties";
import { front } from "./editor/front";
import { noteHost } from "./editor/guard";
import { enterTableAt } from "./editor/table/keys";

/** Never relocate a stale hit, even if the same text occurs elsewhere. */
export function foundRange(doc: Text, found: NoteFound): { from: number; to: number } | undefined {
  const { atUtf16: from, text } = found;
  const to = from + text.length;
  if (from < 0 || to > doc.length || doc.sliceString(from, to) !== text) return undefined;
  return { from, to };
}

/** The single-line find field interprets backslash escapes. */
export function findText(text: string): string {
  return text.replaceAll("\\", "\\\\").replaceAll("\n", "\\n");
}

export function showFound(view: EditorView, found: NoteFound, focus: boolean): void {
  const range = foundRange(view.state.doc, found);
  if (!range) {
    const search = focus && !interrupted();
    if (search) openSearchPanel(view);
    view.dispatch({
      selection: { anchor: 0 },
      annotations: Transaction.addToHistory.of(false),
      effects: [
        ...(search ? [setSearchQuery.of(new SearchQuery({ search: findText(found.text) }))] : []),
        EditorView.scrollIntoView(0, { y: "start" }),
      ],
    });
    // Flush the scroll target first. The first character sits below the editor's top padding.
    view.lineBlockAtHeight(0);
    view.scrollDOM.scrollTop = 0;
    return;
  }
  const { from, to } = range;
  if (view.state.field(rowNote, false) && from < (view.state.field(front, false) ?? 0)) {
    view.state.facet(noteHost)?.say("검색한 글은 이 행의 속성에 있습니다.", true);
    return;
  }
  view.dispatch({
    selection: { anchor: from, head: to },
    userEvent: "select.search",
    annotations: Transaction.addToHistory.of(false),
    effects: EditorView.scrollIntoView(EditorSelection.range(from, to), { y: "center" }),
  });
  if (!focus || interrupted()) return;
  view.focus();
  // EditorHost installs the note language in a microtask on first open.
  const { doc, selection } = view.state;
  queueMicrotask(() => {
    if (
      view.dom.isConnected &&
      view.hasFocus &&
      !interrupted() &&
      view.state.doc === doc &&
      view.state.selection === selection
    )
      enterTableAt(view, from, true);
  });
}
