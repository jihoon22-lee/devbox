import { NETWORK_BLOCKED, networkFreeDiagram } from "./mermaidPolicy";
import { sanitizeDiagram } from "./safeSvg";

let renders = 0;

/**
 * Where mermaid lays a diagram out before it is shown. In the body itself, its default, the diagram makes
 * the page longer for a moment, and an editor that scrolls just then scrolls the whole window with it.
 */
function drawingBoard(): HTMLElement {
  const board = document.body.appendChild(document.createElement("div"));
  board.style.cssText = "position: fixed; inset: 0; overflow: hidden; visibility: hidden";
  return board;
}

export async function drawDiagram(source: string): Promise<{ svg: DocumentFragment } | { refused: string }> {
  try {
    if (!networkFreeDiagram(source)) return { refused: NETWORK_BLOCKED };
    const { default: mermaid } = await import("mermaid");
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      htmlLabels: false,
      flowchart: { htmlLabels: false },
      layout: "dagre",
      theme: "default",
      look: "classic",
    });

    const board = drawingBoard();
    try {
      const { svg } = await mermaid.render(`devbox-mermaid-${++renders}`, source, board);
      return { svg: sanitizeDiagram(svg) };
    } finally {
      board.remove();
    }
  } catch {
    return { refused: "다이어그램을 그리지 못했습니다. 문법을 확인해 주세요." };
  }
}
