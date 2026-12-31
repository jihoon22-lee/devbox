import { drawDiagram } from "./diagram";
import type { trackReadingEnd } from "./readWindow";

/** Give nearby diagrams priority, and serialize jobs so each has its full deadline. */
export function readDiagrams(
  host: HTMLElement,
  sources: string[],
  windowed: boolean,
  end: ReturnType<typeof trackReadingEnd>,
) {
  const pending = new Set<HTMLElement>();
  const nearby = new Set<HTMLElement>();
  const waiting = new Set<HTMLElement>();
  let drawing: { block: HTMLElement; controller: AbortController } | undefined;
  let rest: ReturnType<typeof setTimeout> | undefined;

  // Once the window settles, finish the rest of its diagrams too. This
  // includes the ones reached by finding text or reading with a screen reader.
  function finishLater() {
    clearTimeout(rest);
    if (!observer || drawing || !pending.size) return;
    rest = setTimeout(() => {
      for (const block of pending) waiting.add(block);
      void drain();
    }, 250);
  }

  async function drain() {
    if (drawing) return;
    clearTimeout(rest);
    try {
      // The viewport can change while a previous background job runs.
      while (nearby.size || waiting.size) {
        const block = (nearby.size ? nearby : waiting).values().next().value!;
        const controller = new AbortController();
        drawing = { block, controller };
        nearby.delete(block);
        waiting.delete(block);
        observer?.unobserve(block);
        const source = sources[Number(block.dataset.idx)]!;
        const result = await drawDiagram(source, controller.signal);
        // A block can already be watched again for a later turn.
        if (controller.signal.aborted || !result || !pending.delete(block)) continue;
        // The reader may have scrolled up while the diagram was drawing.
        const atEnd = end.atEnd();
        if ("svg" in result) block.replaceChildren(result.svg);
        else {
          const text = document.createElement("pre");
          text.textContent = source;
          block.replaceChildren(result.refused, text);
        }
        if (atEnd) end.restore();
      }
    } finally {
      drawing = undefined;
      finishLater();
    }
  }

  const observer =
    windowed && sources.length && typeof IntersectionObserver !== "undefined"
      ? new IntersectionObserver(
          (entries) => {
            for (const { target, isIntersecting } of entries) {
              const block = target as HTMLElement;
              if (!pending.has(block) || (block === drawing?.block && !drawing.controller.signal.aborted)) continue;
              if (isIntersecting) nearby.add(block);
              else nearby.delete(block);
            }
            void drain();
          },
          { root: host.parentElement, rootMargin: "512px 0px" },
        )
      : undefined;

  return {
    watch(node: HTMLElement) {
      if (!sources.length) return;
      const blocks = [...node.querySelectorAll<HTMLElement>(".mermaid-block")].filter(
        (block) => block.dataset.reason !== "budget" && sources[Number(block.dataset.idx)]?.trim(),
      );
      if (!blocks.length) return;
      for (const block of blocks) {
        pending.add(block);
        if (observer) observer.observe(block);
        else waiting.add(block);
      }
      if (observer) finishLater();
      else void drain();
      return () => {
        for (const block of blocks) {
          if (drawing?.block === block) drawing.controller.abort();
          pending.delete(block);
          nearby.delete(block);
          waiting.delete(block);
          observer?.unobserve(block);
        }
        finishLater();
      };
    },
    stop() {
      clearTimeout(rest);
      drawing?.controller.abort();
      observer?.disconnect();
      pending.clear();
      nearby.clear();
      waiting.clear();
    },
  };
}
