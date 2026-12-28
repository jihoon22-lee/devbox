/** Draws the callouts of a note that is read: the daemon gives them as quotes. */
import { chevron, icon } from "./icons";
import { calloutKind, readCallout } from "./markdown/callouts";

/** The button says what it does, and `body` is hidden or not. */
export function foldCallout(button: HTMLElement, body: HTMLElement, closed: boolean): void {
  body.hidden = closed;
  button.setAttribute("aria-expanded", String(!closed));
  button.setAttribute("aria-label", closed ? "펴기" : "접기");
  button.title = closed ? "펴기" : "접기";
}

const isEmpty = (node: Element) => !node.textContent?.trim() && !node.children.length;

/** Takes the nodes of the first line out of `paragraph`, with the line break that ends it. */
function firstLine(paragraph: Element, into: Element): void {
  for (let node = paragraph.firstChild; node; node = paragraph.firstChild) {
    const end = node instanceof Text ? node.data.indexOf("\n") : -1;
    if (node instanceof HTMLBRElement) {
      node.remove();
      break;
    }
    const rest = node instanceof Text && end >= 0 ? node.splitText(end) : null;
    into.append(node);
    if (rest) break;
  }
  const next = paragraph.firstChild;
  if (next instanceof Text) next.data = next.data.replace(/^\n/, "");
}

function dress(quote: HTMLElement, icons: boolean): void {
  const paragraph = quote.firstElementChild;
  const text = paragraph?.firstChild;
  if (!paragraph?.matches("p") || !(text instanceof Text)) return;
  const [line = ""] = text.data.split("\n", 1);
  const found = readCallout(line);
  if (!found) return;
  // `[!NOTE]**글**`: a blank is missing.
  const next = text.nextSibling;
  if (!found.title && line === text.data && next && !(next instanceof HTMLBRElement) && !/[ \t]$/.test(line)) return;

  const { ownerDocument: page } = quote;
  const { label, tone, icon: name } = calloutKind(found.word);
  const head = page.createElement("div");
  const title = page.createElement("strong");
  head.dataset.calloutTitle = "";
  text.deleteData(0, /^[ \t]*\[![^\]]*\][+-]?[ \t]*/.exec(line)?.[0].length ?? 0);
  firstLine(paragraph, title);
  if (isEmpty(title)) title.textContent = label;
  if (isEmpty(paragraph)) paragraph.remove();
  if (icons) head.append(icon(name));
  head.append(title);

  const body = page.createElement("div");
  body.dataset.calloutBody = "";
  body.append(...quote.childNodes);
  quote.dataset.callout = tone;
  quote.append(head);
  if (isEmpty(body)) return;
  quote.append(body);
  if (!found.fold) return;
  const button = page.createElement("button");
  button.type = "button";
  button.dataset.calloutFold = "";
  if (icons) button.append(chevron());
  foldCallout(button, body, found.fold === "-");
  head.append(button);
}

/** The inert text pass needs the exact same titles and folds as a displayed
 * section, but its SVG icons would be discarded before insertion. */
export function dressCallouts(root: DocumentFragment, purpose?: "text"): void {
  for (const quote of root.querySelectorAll("blockquote")) dress(quote, purpose !== "text");
}
