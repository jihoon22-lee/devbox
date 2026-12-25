import type { Extension } from "@codemirror/state";
import { apart } from "./apart";
import { blockKeys } from "./blockKeys";
import { caret } from "./caret";
import { guard } from "./guard";
import { handles } from "./handles";
import { links } from "./links";
import { look } from "./look";
import { marks } from "./marks";
import { near } from "./near";
import { slash } from "./slash";

/** All of the edit view, first the one that wins. */
export const editLayer: Extension = [guard, slash, blockKeys, caret, apart, marks, links, near, look, handles];
