/**
 * A character that is not seen, or that changes the order of what is seen, is shown by its number, so that
 * no words go to a tool that the user does not see. The text stays as it is.
 */
import { RangeSetBuilder } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  type EditorView,
  ViewPlugin,
  type ViewUpdate,
  WidgetType,
} from "@codemirror/view";
import { codeOf, HIDDEN } from "../unseen";

class Unseen extends WidgetType {
  constructor(readonly code: number) {
    super();
  }
  eq(other: Unseen) {
    return other.code === this.code;
  }
  toDOM() {
    const mark = document.createElement("span");
    mark.className = "cm-specialChar";
    mark.textContent = codeOf(this.code);
    mark.setAttribute("aria-label", `보이지 않는 문자 ${mark.textContent}`);
    return mark;
  }
  ignoreEvent() {
    return false;
  }
}

/** Of whole lines: whether a character is marked depends on its neighbours. */
function marksOf({ state, visibleRanges }: EditorView): DecorationSet {
  const builder = new RangeSetBuilder<Decoration>();
  for (const { from, to } of visibleRanges) {
    for (let at = from; at <= to; ) {
      const line = state.doc.lineAt(at);
      for (const found of line.text.matchAll(HIDDEN)) {
        const start = line.from + found.index;
        if (start >= from && start < to) {
          const widget = new Unseen(found[0].codePointAt(0)!);
          builder.add(start, start + found[0].length, Decoration.replace({ widget }));
        }
      }
      at = line.to + 1;
    }
  }
  return builder.finish();
}

export const unseenMarks = ViewPlugin.fromClass(
  class {
    decorations: DecorationSet;
    constructor(view: EditorView) {
      this.decorations = marksOf(view);
    }
    update(update: ViewUpdate) {
      if (update.docChanged || update.viewportChanged) this.decorations = marksOf(update.view);
    }
  },
  { decorations: (plugin) => plugin.decorations },
);
