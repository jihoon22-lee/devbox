/**
 * The colours of the code in fences and of HTML. CodeMirror's own highlighter walks from the start of the
 * note to each visible range, which is slow in a long one; this one begins at the first block in view.
 */
import { type HighlightStyle, syntaxTree } from "@codemirror/language";
import type { Extension, Range } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import { highlightTree } from "@lezer/highlight";
import { fenceStyle } from "../../../ui/code/theme";
import { plugin } from "./guard";
import { asked, renewed } from "./marks";

type Tree = ReturnType<typeof syntaxTree>;
interface Span {
  from: number;
  to: number;
}

/** What `highlightTree` gives for the whole tree, cut to `ranges`. */
export function nearSpans(tree: Tree, style: HighlightStyle, ranges: readonly Span[]): [number, number, string][] {
  const found: [number, number, string][] = [];
  for (const { from, to } of ranges)
    for (let block = tree.topNode.childAfter(from); block && block.from < to; block = block.nextSibling) {
      const at = block.from;
      const add = (from: number, to: number, classes: string) => found.push([at + from, at + to, classes]);
      highlightTree(block.toTree(), style, add, Math.max(0, from - at), Math.min(block.to, to) - at);
    }
  return found;
}

const COLOURED =
  /^(FencedCode|HTMLBlock|CommentBlock|ProcessingInstructionBlock|HTMLTag|Comment|ProcessingInstruction)$/;

/** The parts of `ranges` that are code or HTML. */
function coloured(tree: Tree, ranges: readonly Span[]): Span[] {
  const found: Span[] = [];
  for (const { from, to } of ranges)
    tree.iterate({
      from,
      to,
      enter(node) {
        if (!COLOURED.test(node.name)) return true;
        const part = { from: Math.max(from, node.from), to: Math.min(to, node.to) };
        if (part.from < part.to) found.push(part);
        return false;
      },
    });
  return found;
}

const looks = new Map<string, Decoration>();
function look(classes: string): Decoration {
  let known = looks.get(classes);
  if (!known) looks.set(classes, (known = Decoration.mark({ class: classes })));
  return known;
}

function colours(view: EditorView): Range<Decoration>[] {
  const tree = syntaxTree(view.state);
  const parts = coloured(tree, view.visibleRanges);
  return nearSpans(tree, fenceStyle, parts).map(([from, to, classes]) => look(classes).range(from, to));
}

const colouring = plugin(
  (view) => {
    let decorations: DecorationSet = Decoration.set(colours(view), true);
    return {
      get decorations() {
        return decorations;
      },
      update(update) {
        const { docChanged, viewportChanged, startState, state } = update;
        if (docChanged || viewportChanged || syntaxTree(startState) !== syntaxTree(state) || asked(update))
          decorations = renewed(decorations, update, () => colours(view));
      },
    };
  },
  { decorations: (value) => value.decorations },
);

export const near: Extension = [fenceStyle.module ? EditorView.styleModule.of(fenceStyle.module) : [], colouring];
