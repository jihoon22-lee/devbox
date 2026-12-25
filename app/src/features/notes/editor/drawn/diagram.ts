import type { EditorView } from "@codemirror/view";
import { DIAGRAM_TIMEOUT, drawDiagram } from "../../diagram";
import type { Drawer } from "../blocks";
import { later, SafeWidget, soon } from "../guard";
import { entered } from "../touch";
import { body, fence } from "./code";
import { keepCursor, opens, show } from "./open";

interface Drawing {
  svg: DocumentFragment;
  height: number;
}

const saved = new Map<string, Drawing>();
const drawing = new Map<string, ReturnType<typeof drawDiagram>>();
function request(source: string) {
  let pending = drawing.get(source);
  if (!pending) {
    pending = drawDiagram(source).finally(() => drawing.delete(source));
    drawing.set(source, pending);
  }
  return pending;
}

interface Place {
  current: Diagram;
  revision: number;
  ends: (() => void)[];
}
const places = new WeakMap<HTMLElement, Place>();

class Diagram extends SafeWidget {
  override readonly block = true;
  constructor(
    readonly source: string,
    readonly behind: number,
  ) {
    super();
  }
  override get estimatedHeight() {
    return saved.get(this.source)?.height ?? -1;
  }
  same(other: this) {
    return this.source === other.source && this.behind === other.behind;
  }
  draw(view: EditorView) {
    const dom = document.createElement("div");
    dom.className = "cm-note-diagram";
    const ends = opens(view, dom, (pos) => view.state.doc.lineAt(pos - (places.get(dom)?.current.behind ?? 0)).to + 1);
    places.set(dom, { current: this, ends, revision: 0 });
    this.paint(dom, view, false);
    return dom;
  }
  override redraw(dom: HTMLElement, view: EditorView) {
    const place = places.get(dom);
    if (!place) return false;
    const changed = place.current.source !== this.source;
    place.current = this;
    if (changed) this.paint(dom, view, true);
    return true;
  }
  private paint(dom: HTMLElement, view: EditorView, changed: boolean) {
    const { source } = this;
    // Editing back to the same text still starts a fresh 300 ms pause.
    const revision = ++places.get(dom)!.revision;
    const live = () => places.get(dom)?.revision === revision && view.contentDOM.contains(dom);
    const show = (entry: Drawing) => {
      saved.delete(source);
      saved.set(source, entry);
      if (saved.size > 50) saved.delete(saved.keys().next().value!);
      // A separate tree for each copy keeps Mermaid's IDs, fragment URLs, CSS and ARIA references local.
      const picture = document.createElement("div");
      const root = picture.attachShadow({ mode: "open" });
      root.append(entry.svg.cloneNode(true));
      const svg = root.querySelector("svg");
      if (svg) {
        svg.style.display = "block";
        svg.style.maxWidth ||= "100%";
        svg.style.height = "auto";
      }
      dom.replaceChildren(picture);
      view.requestMeasure({
        read: () => {
          if (live()) entry.height = dom.offsetHeight;
        },
      });
    };
    const hit = !changed && saved.get(source);
    if (hit) return show(hit);
    dom.querySelector("pre")?.remove();
    const reason = dom.querySelector(".cm-note-reason") ?? document.createElement("div");
    reason.className = "cm-note-reason";
    reason.textContent = "다이어그램을 그리는 중입니다.";
    dom.append(reason);
    const run = () => {
      if (!live()) return;
      const ready = saved.get(source);
      if (ready) return keepCursor(view, dom, () => show(ready));
      void request(source).then((result) =>
        soon(view, () => {
          if (!live()) return;
          if ("svg" in result) keepCursor(view, dom, () => show({ svg: result.svg, height: -1 }));
          else
            keepCursor(view, dom, () => {
              reason.textContent = result.refused;
              if (result.refused === DIAGRAM_TIMEOUT || !dom.firstElementChild?.shadowRoot) {
                const text = document.createElement("pre");
                text.textContent = source;
                dom.append(text);
              }
              view.requestMeasure();
            });
        }),
      );
    };
    if (changed) later(view, run, 300);
    else soon(view, run);
  }
  override gone(dom: HTMLElement) {
    for (const off of places.get(dom)?.ends ?? []) off();
    places.delete(dom);
  }
}

export const diagram: Drawer = {
  draw(state, seen) {
    if (seen.name !== "FencedCode" || fence(seen) !== "diagram") return null;
    const { from, to } = seen;
    const open = entered(state, from, to);
    return [show(new Diagram(body(seen.text), open ? to - from : 0), from, to, open)];
  },
};
