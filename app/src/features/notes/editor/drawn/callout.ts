/** A callout: each line has the colour of its kind, and the first one is the title. `marks.ts` draws what is in them. */
import type { Range } from "@codemirror/state";
import { Decoration } from "@codemirror/view";
import { type CalloutKind, calloutKind, calloutOn } from "../../markdown/callouts";
import type { Drawer } from "../blocks";

const looks = new Map<string, Decoration>();
function look(tone: CalloutKind["tone"], first: boolean): Decoration {
  const name = `cm-note-callout cm-note-tone-${tone}${first ? " cm-note-callout-title" : ""}`;
  let known = looks.get(name);
  if (!known) looks.set(name, (known = Decoration.line({ class: name })));
  return known;
}

export const callout: Drawer = {
  draw({ doc }, { name, from, to }) {
    const found = name === "Blockquote" ? calloutOn(doc.lineAt(from).text) : null;
    if (!found) return null;
    const { tone } = calloutKind(found.word);
    const lines: Range<Decoration>[] = [];
    for (let at = from; at <= to; at = doc.lineAt(at).to + 1) lines.push(look(tone, at === from).range(at));
    return lines;
  },
};
