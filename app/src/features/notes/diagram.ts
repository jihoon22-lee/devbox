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

export const DIAGRAM_TIMEOUT = "다이어그램을 그리는 데 10초가 넘게 걸렸습니다.";
type Result = { svg: DocumentFragment } | { refused: string };

// Mermaid serializes renders internally. A timed-out job can still own that queue.
// Serialize here too, so only a recovery render needs to bypass a stuck queue.
let ready = Promise.resolve();
let rendering = false;

export function drawDiagram(source: string, signal: AbortSignal): Promise<Result | undefined>;
export function drawDiagram(source: string): Promise<Result>;
export async function drawDiagram(source: string, signal?: AbortSignal): Promise<Result | undefined> {
  if (signal?.aborted) return;
  if (!networkFreeDiagram(source)) return { refused: NETWORK_BLOCKED };
  let board: HTMLElement | undefined;
  let expired = false;
  const timeout = { refused: DIAGRAM_TIMEOUT };
  let timer: ReturnType<typeof setTimeout>;
  const deadline = new Promise<Result>((resolve) => {
    timer = setTimeout(() => {
      expired = true;
      resolve(timeout);
    }, 10000);
  });
  const previous = ready;
  const draw = async (): Promise<Result | undefined> => {
    // Never release the shared queue while a previous render is still
    // active. Retired readers skip their turn once it reaches them.
    await previous;
    if (signal?.aborted) return;
    if (expired) return timeout;
    const { default: mermaid } = await import("mermaid");
    if (signal?.aborted) return;
    if (expired) return timeout;
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      htmlLabels: false,
      flowchart: { htmlLabels: false },
      layout: "dagre",
      theme: "default",
      look: "classic",
    });
    board = drawingBoard();
    const id = `devbox-mermaid-${++renders}`;
    const recover = rendering && mermaid.mermaidAPI;
    if (!recover) rendering = true;
    try {
      const { svg } = await (recover || mermaid).render(id, source, board);
      if (signal?.aborted) return;
      return expired ? timeout : { svg: sanitizeDiagram(svg) };
    } finally {
      if (!recover) rendering = false;
    }
  };
  const result = Promise.race([draw(), deadline]).catch(() => ({
    refused: "다이어그램을 그리지 못했습니다. 문법을 확인해 주세요.",
  }));
  ready = result.then(() => {});
  try {
    return await result;
  } finally {
    clearTimeout(timer!);
    board?.remove();
  }
}
