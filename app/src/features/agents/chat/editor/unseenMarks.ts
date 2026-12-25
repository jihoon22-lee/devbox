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
import { UNSEEN_CLASS } from "../unseen";

/** What a zero width joiner or non-joiner joins: pictures, and letters of the scripts that write them. */
const JOINED = `[\\p{Extended_Pictographic}\\p{Emoji_Modifier}\\uFE0F${[
  "Arabic",
  "Syriac",
  "Nko",
  "Devanagari",
  "Bengali",
  "Gurmukhi",
  "Gujarati",
  "Oriya",
  "Tamil",
  "Telugu",
  "Kannada",
  "Malayalam",
  "Sinhala",
  "Myanmar",
  "Khmer",
  "Mongolian",
]
  .map((script) => `\\p{Script_Extensions=${script}}`)
  .join("")}]`;
const JOINER = "[\\u200C\\u200D]";
/** Variation selectors, which choose how the character before them looks. */
const SELECTOR = "[\\u180B-\\u180D\\u180F\\uFE00-\\uFE0F\\u{E0100}-\\u{E01EF}]";
const SELECTED = "[\\p{Emoji}\\p{Extended_Pictographic}\\p{Ideographic}\\p{Sm}\\p{Script=Mongolian}]";

const HIDDEN = new RegExp(
  [
    // With the places of the tag block that have no character, and the one that stands for an object.
    `(?![\\t\\n]|${JOINER})[${UNSEEN_CLASS}\\u{E0000}-\\u{E007F}\\uFFFC]`,
    // A joiner that does not stand between two that it joins.
    `(?<!${JOINED})${JOINER}`,
    `${JOINER}(?!${JOINED})`,
    // A selector with nothing to choose for.
    `(?<!${SELECTED})${SELECTOR}`,
    `(?<=${SELECTOR})${SELECTOR}`,
  ].join("|"),
  "gu",
);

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
    mark.textContent = `\\u{${this.code.toString(16)}}`;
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
