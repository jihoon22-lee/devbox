import { Decoration, type EditorView } from "@codemirror/view";
import type { Drawer, Seen } from "../blocks";
import { noteHost, on, SafeWidget } from "../guard";
import { cursorIn } from "../touch";

/** Only top-level fences with both marks have a body that can be copied or drawn. */
export function fence(seen: Pick<Seen, "name" | "node" | "shift" | "text">) {
  const { name, node, shift } = seen;
  if (name !== "FencedCode" || node.getChildren("CodeMark").length !== 2) return null;
  const info = node.getChild("CodeInfo");
  const label = info ? seen.text.slice(info.from - shift, info.to - shift).trim() : "";
  return /^devbox-db(?:\s|$)/.test(label) ? "database" : label === "mermaid" ? "diagram" : "code";
}

export function body(text: string): string {
  const lines = text.split("\n");
  const indent = lines[0]?.match(/^ */)?.[0].length ?? 0;
  return lines
    .slice(1, -1)
    .map((line) => {
      let i = 0;
      while (i < indent && line[i] === " ") i++;
      if (i < indent && line[i] === "\t") return " ".repeat(4 - indent) + line.slice(i + 1);
      return line.slice(i);
    })
    .join("\n");
}

const listeners = new WeakMap<HTMLElement, (() => void)[]>();
class Copy extends SafeWidget {
  constructor(
    readonly text: string,
    readonly inside: boolean,
  ) {
    super();
  }
  same(other: this) {
    return this.text === other.text && this.inside === other.inside;
  }
  draw(view: EditorView) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "cm-note-copy";
    button.textContent = "복사";
    button.tabIndex = -1;
    button.toggleAttribute("data-inside", this.inside);
    listeners.set(button, [
      on(view, button, "mousedown", (e) => e.preventDefault()),
      on(view, button, "click", () => view.state.facet(noteHost)?.copy(body(this.text))),
      on(view, view.contentDOM, "mouseover", (event) => {
        const line = (event.target as Element).closest(".cm-line");
        const at = line ? view.posAtDOM(line) : -1;
        const from = view.state.doc.lineAt(view.posAtDOM(button)).from;
        button.toggleAttribute("data-over", from <= at && at <= from + this.text.length);
      }),
      on(view, view.contentDOM, "mouseleave", () => button.removeAttribute("data-over")),
    ]);
    return button;
  }
  override gone(dom: HTMLElement) {
    for (const off of listeners.get(dom) ?? []) off();
  }
}

export const code: Drawer = {
  draw(state, seen) {
    if (seen.name !== "FencedCode" || fence(seen) !== "code") return null;
    const widget = new Copy(seen.text, cursorIn(state, seen.from, seen.to));
    return [Decoration.widget({ widget, side: 1 }).range(state.doc.lineAt(seen.from).to)];
  },
};
