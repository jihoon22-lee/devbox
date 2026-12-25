import { Decoration, type EditorView } from "@codemirror/view";
import type { Drawer } from "../blocks";
import { SafeWidget } from "../guard";
import { entered } from "../touch";
import { body, fence } from "./code";
import { opens } from "./open";

function idOf(source: string): string | null {
  try {
    const id = JSON.parse(source)?.id;
    return typeof id === "string" ? id : null;
  } catch {
    return null;
  }
}

const listeners = new WeakMap<HTMLElement, (() => void)[]>();
export class DatabaseBox extends SafeWidget {
  override readonly block = true;
  constructor(
    readonly id: string | null,
    readonly source: string,
  ) {
    super();
  }
  same(other: this) {
    return other.source === this.source && other.id === this.id;
  }
  draw(view: EditorView) {
    const box = document.createElement("div");
    box.className = "cm-note-database";
    box.textContent = this.id ? "데이터베이스 · " + this.id : "데이터베이스";
    listeners.set(
      box,
      opens(view, box, (pos) => view.state.doc.lineAt(pos).to + 1),
    );
    return box;
  }
  override gone(dom: HTMLElement) {
    for (const off of listeners.get(dom) ?? []) off();
  }
}

export const database: Drawer = {
  draw(state, seen) {
    const { name, from, to } = seen;
    if (name !== "FencedCode" || entered(state, from, to) || fence(seen) !== "database") return null;
    const source = body(seen.text);
    return [Decoration.replace({ block: true, widget: new DatabaseBox(idOf(source), source) }).range(from, to)];
  },
};
