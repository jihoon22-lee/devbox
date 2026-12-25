import type { Range } from "@codemirror/state";
import type { Decoration, EditorView } from "@codemirror/view";
import { documentId } from "../../../documents/editorLayer";
import { useDocuments } from "../../../documents/store";
import type { Drawer } from "../blocks";
import { noteHost, on, SafeWidget, soon } from "../guard";
import { addressOf } from "../marks";
import { keepPictureSize, pictureSize } from "../pictureSizes";
import { entered } from "../touch";
import { keepCursor, opens, show } from "./open";

type Answer = HTMLImageElement | HTMLSpanElement;
interface Saved {
  id: string;
  answer: Answer;
  bytes: number;
}
const saved = new Map<string, Saved>();
const LIMIT = 32 * 1024 * 1024;
let bytes = 0;
function forget(key: string) {
  bytes -= saved.get(key)?.bytes ?? 0;
  saved.delete(key);
}
function keep(key: string, id: string, answer: Answer) {
  const cost = (key.length + answer.outerHTML.length) * 2;
  if (cost > LIMIT) return;
  while (bytes + cost > LIMIT) forget(saved.keys().next().value!);
  // Retain only the answer, without the rest of the render fragment.
  answer.remove();
  saved.set(key, { id, answer, bytes: cost });
  bytes += cost;
}

interface Waiting {
  view: EditorView;
  put: (answer?: Answer) => void;
}
interface Request {
  id: string;
  line: string;
  waiting: Set<Waiting>;
  running: boolean;
}
const requests = new Map<string, Request>();
let active = 0;
useDocuments.subscribe(({ docs }, previous) => {
  if (docs === previous.docs) return;
  for (const id of Object.keys(previous.docs)) {
    if (docs[id]) continue;
    for (const [key, item] of saved) if (item.id === id) forget(key);
    for (const [key, item] of requests) if (item.id === id) requests.delete(key);
  }
});

/** All mounted copies share one request. Only running requests survive the last widget leaving. */
function pump() {
  for (const [key, request] of requests) {
    if (active === 2) break;
    if (request.running) continue;
    const { id, line, waiting } = request;
    const host = waiting.values().next().value?.view.state.facet(noteHost);
    if (!host || host.docId() !== id) {
      requests.delete(key);
      continue;
    }
    active++;
    request.running = true;
    void host
      .render(line)
      .then((fragment) => fragment.querySelector<Answer>("img,.md-image-missing") ?? undefined)
      .catch(() => undefined)
      .then((answer) => {
        active--;
        if (requests.get(key) === request) {
          requests.delete(key);
          if (answer && host.docId() === id) {
            if (answer.localName === "img") keep(key, id, answer);
            for (const entry of waiting) entry.put(answer);
          } else for (const entry of waiting) entry.put();
        }
        pump();
      });
  }
}

function ask(id: string, line: string, entry: Waiting) {
  const key = JSON.stringify([id, line]);
  const hit = saved.get(key);
  if (hit) {
    saved.delete(key);
    saved.set(key, hit);
    entry.put(hit.answer);
    return;
  }
  const request = requests.get(key) ?? { id, line, waiting: new Set<Waiting>(), running: false };
  requests.set(key, request);
  request.waiting.add(entry);
  pump();
  return () => {
    request.waiting.delete(entry);
    if (!request.running && !request.waiting.size && requests.get(key) === request) requests.delete(key);
  };
}

const listeners = new WeakMap<HTMLElement, (() => void)[]>();
class Picture extends SafeWidget {
  override readonly block = true;
  constructor(
    readonly id: string,
    readonly line: string,
    readonly src: string,
  ) {
    super();
  }
  override get estimatedHeight() {
    return pictureSize(this.id, this.src)?.height ?? -1;
  }
  same(other: this) {
    return other.id === this.id && other.line === this.line;
  }
  draw(view: EditorView) {
    const dom = document.createElement("div");
    dom.className = "cm-note-picture";
    const ends = opens(view, dom, (pos) => view.state.doc.lineAt(pos).to);
    listeners.set(dom, ends);
    const size = pictureSize(this.id, this.src);
    if (size) {
      const space = document.createElement("div");
      space.style.width = size.width + "px";
      space.style.maxWidth = "100%";
      space.style.aspectRatio = size.width + " / " + size.height;
      dom.append(space);
    }
    const live = () => view.contentDOM.contains(dom) && view.state.facet(noteHost)?.docId() === this.id;
    const put = (answer?: Answer) =>
      soon(view, () => {
        if (!live()) return;
        const element = answer?.cloneNode(true) as Answer | undefined;
        if (element?.localName === "img") {
          const img = element as HTMLImageElement;
          if (size) {
            img.width = size.width;
            img.height = size.height;
          }
          ends.push(
            on(view, img, "error", () => {
              if (!live()) return;
              forget(JSON.stringify([this.id, this.line]));
              dom.replaceChildren(this.line);
              view.requestMeasure();
            }),
          );
          ends.push(
            on(view, img, "load", () => {
              if (!live()) return;
              keepPictureSize(this.id, this.src, { width: img.naturalWidth, height: img.naturalHeight });
              view.requestMeasure();
            }),
          );
        }
        keepCursor(view, dom, () => {
          dom.replaceChildren(element ?? this.line);
          view.requestMeasure();
        });
      });
    soon(view, () => {
      if (!live()) return;
      const cancel = ask(this.id, this.line, { view, put });
      if (cancel) ends.push(cancel);
    });
    return dom;
  }
  override gone(dom: HTMLElement) {
    for (const off of listeners.get(dom) ?? []) off();
  }
}

export const picture: Drawer = {
  draw(state, { name, node, from, shift }) {
    if (name !== "Paragraph") return null;
    const found: Range<Decoration>[] = [];
    const id = state.facet(documentId) ?? state.facet(noteHost)?.docId() ?? "";
    const offset = from - shift;
    for (const image of node.getChildren("Image")) {
      const line = state.doc.lineAt(offset + image.from);
      if (line.from !== offset + image.from || line.to !== offset + image.to) continue;
      const url = addressOf(image);
      if (!url) continue;
      const src = state.sliceDoc(offset + url.from, offset + url.to);
      found.push(show(new Picture(id, line.text, src), line.from, line.to, entered(state, line.from, line.to)));
    }
    return found.length ? found : null;
  },
};
