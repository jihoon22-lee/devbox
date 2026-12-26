/** Icons for what is made without React: widgets of the editor and the page of a note that is read. */

export type IconName = "info" | "check" | "question" | "warning" | "stop" | "quote";

/** The shapes of lucide: `info`, `circle-check`, `circle-question-mark`, `triangle-alert`, `octagon-x`, `quote`. */
const RING = "M2 12a10 10 0 1 0 20 0 10 10 0 1 0-20 0";
const SHAPES: Record<IconName, readonly string[]> = {
  info: [RING, "M12 16v-4", "M12 8h.01"],
  check: [RING, "m9 12 2 2 4-4"],
  question: [RING, "M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3", "M12 17h.01"],
  warning: ["m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3", "M12 9v4", "M12 17h.01"],
  stop: [
    "m15 9-6 6",
    "M2.586 16.726A2 2 0 0 1 2 15.312V8.688a2 2 0 0 1 .586-1.414l4.688-4.688A2 2 0 0 1 8.688 2h6.624a2 2 0 0 1 1.414.586l4.688 4.688A2 2 0 0 1 22 8.688v6.624a2 2 0 0 1-.586 1.414l-4.688 4.688a2 2 0 0 1-1.414.586H8.688a2 2 0 0 1-1.414-.586z",
    "m9 9 6 6",
  ],
  quote: [
    "M16 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z",
    "M5 3a2 2 0 0 0-2 2v6a2 2 0 0 0 2 2 1 1 0 0 1 1 1v1a2 2 0 0 1-2 2 1 1 0 0 0-1 1v2a1 1 0 0 0 1 1 6 6 0 0 0 6-6V5a2 2 0 0 0-2-2z",
  ],
};

const SVG = "http://www.w3.org/2000/svg";
function drawn(shape: readonly string[]): SVGSVGElement {
  const svg = document.createElementNS(SVG, "svg");
  const looks = {
    viewBox: "0 0 24 24",
    width: "16",
    height: "16",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "2",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
    "aria-hidden": "true",
  };
  for (const [name, value] of Object.entries(looks)) svg.setAttribute(name, value);
  for (const d of shape) {
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", d);
    svg.append(path);
  }
  return svg;
}

/** 16px high and in the colour of the text. */
export const icon = (name: IconName): SVGSVGElement => drawn(SHAPES[name]);
/** Points to the right, for what is folded. */
export const chevron = (): SVGSVGElement => drawn(["m9 18 6-6-6-6"]);
