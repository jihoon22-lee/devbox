import { syntaxTree } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { apart } from "./apart";
import { blockKeys } from "./blockKeys";
import { blocks } from "./blocks";
import { caret } from "./caret";
import { closed } from "./closed";
import { foldRules } from "./foldRules";
import { guard, listener } from "./guard";
import { handles } from "./handles";
import { links } from "./links";
import { look } from "./look";
import { marks } from "./marks";
import { near } from "./near";
import { restoredLetter } from "./restoredLetter";
import { slash } from "./slash";
import { tableKeys } from "./table/keys";

/** All of the edit view, first the one that wins. Fold keys precede those of the hidden blocks. */
export const editLayer: Extension = [
  guard,
  slash,
  foldRules,
  tableKeys,
  closed,
  blockKeys,
  blocks,
  caret,
  apart,
  marks,
  links,
  near,
  look,
  handles,
  restoredLetter,
  EditorView.scrollHandler.of((view, range) => {
    // A heading jump can carry only a scroll effect, consumed during the pending measure.
    view.plugin(restoredLetter)?.scrollTo(range);
    return false;
  }),
  listener((update) => {
    if (update.docChanged || update.selectionSet) return;
    const parsed = syntaxTree(update.startState) !== syntaxTree(update.state);
    if (parsed || (update.heightChanged && !update.transactions.length))
      update.view.plugin(restoredLetter)?.afterLayout(parsed, update.heightChanged);
  }),
];
