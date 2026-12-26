/** The front matter as one line: its names and values. It is not read as YAML. */
import { StateEffect } from "@codemirror/state";
import { Decoration, type EditorView } from "@codemirror/view";
import { whenQuiet } from "../../../documents/composition";
import { frontApart } from "../../../documents/outsideText";
import { frontEnd } from "../../markdown/front";
import type { Drawer } from "../blocks";
import { field, on, SafeWidget } from "../guard";
import { propertyKey } from "../propertyKey";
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

/** Only the daemon decides if the candidate is a row. */
export function maybeRow(front: string) {
  return front.split("\n").some((line) => propertyKey(line) === "devbox-row");
}

export function otherProperties(front: string, hidden: ReadonlySet<string>) {
  return properties(front)
    .filter(([key]) => !hidden.has(propertyKey(key + ":") ?? key))
    .map(([key, value]) => (value ? key + " " + value : key))
    .join(" · ");
}

export const setRowNote = StateEffect.define<boolean>();
export const rowNote = field<boolean>({
  create: () => false,
  update(value, tr) {
    for (const effect of tr.effects) if (effect.is(setRowNote)) return effect.value;
    return value;
  },
  empty: false,
  moved: (value) => value,
  provide: () =>
    frontApart.of((from, to) => {
      const a = frontEnd(from),
        b = frontEnd(to);
      return maybeRow(from.sliceString(0, a)) || maybeRow(to.sliceString(0, b)) ? [a, b] : null;
    }),
});

class HiddenProperties extends SafeWidget {
  override readonly block = true;
  same() {
    return true;
  }
  draw() {
    const box = document.createElement("div");
    box.style.height = "0";
    box.style.overflow = "hidden";
    box.setAttribute("aria-hidden", "true");
    return box;
  }
}

export const front: Drawer = {
  closed: (state) => !!state.field(rowNote, false),
  draw(state, seen) {
    const { name, from, to } = seen;
    if (name === "FrontMatter" && state.field(rowNote, false))
      return [Decoration.replace({ widget: new HiddenProperties(), block: true }).range(from, to)];
    // With no line behind it nobody could type below it.
    if (name !== "FrontMatter" || to === state.doc.length || entered(state, from, to)) return null;
    const text = properties(seen.text).map(([name, value]) => (value ? `${name} ${value}` : name));
    const widget = new Properties(text.join(" · "), state.readOnly);
    return [Decoration.replace({ widget, block: true }).range(from, to)];
  },
};
