import type { Extension } from "@codemirror/state";
import { caret } from "./caret";
import { guard } from "./guard";
import { links } from "./links";
import { look } from "./look";
import { marks } from "./marks";
import { near } from "./near";

/** All of the edit view, first the one that wins. */
export const editLayer: Extension = [guard, caret, marks, links, near, look];
