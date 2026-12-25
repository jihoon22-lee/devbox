/** The front matter as one line: its names and values. It is not read as YAML. */
import { Decoration, type EditorView } from "@codemirror/view";
import { whenQuiet } from "../../../documents/composition";
import type { Drawer } from "../blocks";
import { on, SafeWidget } from "../guard";
import { entered } from "../touch";

/** So much of the front matter is read. The line shows less. */
const LOOKED_AT = 4000;
const PAIR = /^([^\s:#-][^:]*):\s*(.*)$/;
const VALUE = /^\s*-\s+(.*)$/;

/** The names with their values. The `- 값` lines right under a name are values of it. */
export function properties(text: string): [name: string, value: string][] {
  const found: [string, string[]][] = [];
  for (const line of text.slice(0, LOOKED_AT).split("\n").slice(1)) {
    const [, name, value = ""] = PAIR.exec(line) ?? [];
    const more = VALUE.exec(line)?.[1];
    if (name) found.push([name.trim(), value ? [value.trim()] : []]);
    else if (more) found.at(-1)?.[1].push(more.trim());
  }
  return found.map(([name, values]) => [name, values.join(", ")]);
}

const listeners = new WeakMap<HTMLElement, (() => void)[]>();

class Properties extends SafeWidget {
  override readonly block = true;
  constructor(
    private readonly text: string,
    private readonly locked: boolean,
  ) {
    super();
  }
  draw(view: EditorView) {
    const line = document.createElement("div");
    line.className = "cm-note-properties";
    if (!this.locked) line.dataset.opens = "";
    const label = document.createElement("span");
    label.textContent = "속성";
    line.append(label, this.text);
    listeners.set(line, [
      // The text would move away under the pointer if it opened now.
      on(view, line, "mousedown", (event) => event.preventDefault()),
      on(view, line, "click", () => {
        if (this.locked) return;
        whenQuiet(view, () => {
          const { doc } = view.state;
          view.focus();
          view.dispatch({ selection: { anchor: doc.line(Math.min(2, doc.lines)).from }, userEvent: "select" });
        });
      }),
    ]);
    return line;
  }
  same(other: this) {
    return other.text === this.text && other.locked === this.locked;
  }
  override gone(line: HTMLElement) {
    for (const off of listeners.get(line) ?? []) off();
  }
}

export const front: Drawer = {
  draw(state, seen) {
    const { name, from, to } = seen;
    // With no line behind it nobody could type below it.
    if (name !== "FrontMatter" || to === state.doc.length || entered(state, from, to)) return null;
    const text = properties(seen.text).map(([name, value]) => (value ? `${name} ${value}` : name));
    const widget = new Properties(text.join(" · "), state.readOnly);
    return [Decoration.replace({ widget, block: true }).range(from, to)];
  },
};
