import type { Extension } from "@codemirror/state";
import { apart } from "./apart";
import { blockKeys } from "./blockKeys";
import { blocks } from "./blocks";
import { caret } from "./caret";
import { closed } from "./closed";
import { foldRules } from "./foldRules";
import { guard } from "./guard";
import { handles } from "./handles";
import { links } from "./links";
import { look } from "./look";
import { marks } from "./marks";
import { near } from "./near";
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
];
