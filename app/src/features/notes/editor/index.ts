/** What a note's edit view adds to the editor. The order is the precedence. */
import type { Extension } from "@codemirror/state";
import { codeColors } from "../../../ui/code/theme";
import { guard } from "./guard";

export const editLayer: Extension = [guard, codeColors];
