/** What `notes.render` says about the blocks of a note, taken out of the page and handed on. */

/** A top-level block of the note: where its source begins and what shows it. */
export interface ReadBlock {
  at: number;
  element: HTMLElement;
}

const NAME_CHARS = 80;
/** What begins below the first line of an item. */
const BLOCKS = "br, ul, ol, p, pre, table, blockquote, div, hr, h1, h2, h3, h4, h5, h6, details";

/** The first line of the item after its box, as it reads. */
function firstLine(mark: Element): string {
  let text = "";
  const read = (node: Node): boolean => {
    if (node instanceof Element && node.matches(BLOCKS)) return false;
    if (node instanceof Text) text += node.data;
    return [...node.childNodes].every(read);
  };
  for (let node = mark.nextSibling; node && read(node); node = node.nextSibling);
  return [...text.replace(/\s+/g, " ").trim()].slice(0, NAME_CHARS).join("");
}

function box(mark: HTMLElement): HTMLInputElement {
  const [at = "", done] = (mark.dataset.task ?? "").split(":");
  const input = mark.ownerDocument.createElement("input");
  input.type = "checkbox";
  input.defaultChecked = done === "1";
  input.dataset.task = at;
  input.setAttribute("aria-label", firstLine(mark) || "할 일");
  return input;
}

/** A wide table scrolls by itself. */
function wrapTable(table: HTMLTableElement): void {
  const around = table.ownerDocument.createElement("div");
  around.dataset.wide = "";
  table.replaceWith(around);
  around.append(table);
}

/**
 * Takes the marks out of a sanitized fragment and makes the check boxes. The blocks come in the order of
 * the page: in a raw `<table>` the marks were moved ahead of it, so `at` does not grow with them. HTML
 * without marks, a project file, stays as it is.
 */
export function liftMarks(root: DocumentFragment): ReadBlock[] {
  const blocks: ReadBlock[] = [];
  let at: number | undefined;
  for (const element of root.querySelectorAll<HTMLElement>("*")) {
    if (element.matches("span[data-at]")) {
      at = Number(element.dataset.at);
      // The renderer writes a line end after each.
      const { nextSibling } = element;
      if (nextSibling instanceof Text && nextSibling.data.startsWith("\n")) nextSibling.deleteData(0, 1);
      element.remove();
    } else if (at !== undefined && !element.matches("span[data-task]")) {
      blocks.push({ at, element });
      at = undefined;
    }
  }
  for (const mark of root.querySelectorAll<HTMLElement>("span[data-task]")) mark.replaceWith(box(mark));
  if (blocks.length)
    for (const table of root.querySelectorAll("table")) if (!table.parentElement?.closest("table")) wrapTable(table);
  return blocks;
}
