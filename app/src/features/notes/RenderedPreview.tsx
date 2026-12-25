import { type KeyboardEvent, type MouseEvent, type Ref, useLayoutEffect, useRef } from "react";
import type { RenderedNote } from "../../rpc/gen/rpc";
import { openExternal } from "../../shell/external";
import c from "./callouts.module.css";
import { dressCallouts, foldCallout } from "./dressCallouts";
import type { NoteLink } from "./linkTarget";
import { NETWORK_BLOCKED, networkFreeDiagram } from "./mermaidPolicy";
import s from "./notes.module.css";
import { liftMarks, type ReadBlock } from "./readMarks";
import { sanitizePreview } from "./safeHtml";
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

/** Draws each mermaid block from its source list. Strict mode: no HTML labels, no click handlers. */
async function drawMermaid(host: HTMLElement, sources: string[], current: () => boolean) {
  const blocks = [...host.querySelectorAll<HTMLElement>(".mermaid-block")].filter(
    (el) => el.dataset.reason !== "budget" && (sources[Number(el.dataset.idx)] ?? "").trim() !== "",
  );
  if (!blocks.length) return;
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
  for (const el of blocks) {
    if (!current()) return;
    const source = sources[Number(el.dataset.idx)] as string;
    if (!networkFreeDiagram(source)) {
      if (current()) el.textContent = NETWORK_BLOCKED;
      continue;
    }
    const board = drawingBoard();
    try {
      renders += 1;
      const { svg } = await mermaid.render(`devbox-mermaid-${renders}`, source, board);
      if (current()) el.replaceChildren(sanitizeDiagram(svg));
    } catch {
      if (current()) el.textContent = "다이어그램을 그리지 못했습니다. 문법을 확인해 주세요.";
    } finally {
      board.remove();
    }
  }
}

/** Shared inert HTML/Mermaid renderer; callers own data loading and relative links. */
export function RenderedPreview({
  result,
  error,
  label = "미리보기",
  callouts = false,
  tabIndex,
  locked,
  onLink,
  onNoteLink,
  onTask,
  onDrawn,
  scrollRef,
}: {
  result?: RenderedNote;
  error?: string;
  label?: string;
  /** Draws the callouts of a note. In a project file they are quotes. */
  callouts?: boolean;
  /** For a reader who scrolls with the keys. */
  tabIndex?: number;
  /** Why the check boxes are off; empty when there is nothing to say. */
  locked?: string;
  /** A link that is not to the web. */
  onLink?(href: string): void;
  /** A note's own links: given instead of `onLink`, it takes wiki links too. */
  onNoteLink?(link: NoteLink): void;
  /** The box whose `[` is at `at` was pressed. `false` puts it back. */
  onTask?(at: number, checked: boolean): boolean;
  /** The blocks of a note just drawn, before the browser paints them. */
  onDrawn?(blocks: ReadBlock[]): void;
  scrollRef?: Ref<HTMLElement>;
}) {
  const host = useRef<HTMLDivElement>(null);
  const drawn = useRef(onDrawn);
  useLayoutEffect(() => {
    drawn.current = onDrawn;
  });
  useLayoutEffect(() => {
    const el = host.current;
    if (!el) return;
    if (!result) {
      el.replaceChildren();
      return;
    }
    const content = sanitizePreview(result.html);
    const blocks = liftMarks(content);
    if (callouts) dressCallouts(content);
    el.replaceChildren(content);
    drawn.current?.(blocks);
    let live = true;
    void drawMermaid(el, result.mermaid, () => live);
    return () => {
      live = false;
    };
  }, [result, callouts]);
  const off = locked !== undefined || !onTask;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new drawing has new boxes.
  useLayoutEffect(() => {
    for (const box of host.current?.querySelectorAll<HTMLInputElement>("input[data-task]") ?? []) {
      box.disabled = off;
      box.title = locked ?? "";
    }
  }, [result, off, locked]);
  const follow = (link: Element) => {
    const target = link.getAttribute("data-wiki");
    if (target !== null) {
      onNoteLink?.({ kind: "wiki", target });
      return;
    }
    const href = link.getAttribute("data-href") ?? "";
    if (/^https?:\/\//i.test(href)) {
      void openExternal(href);
      return;
    }
    if (!onNoteLink) onLink?.(href);
    // A footnote number is `href="#1"`, which would read as a heading.
    else if (!link.closest(".footnote-reference")) onNoteLink({ kind: "md", href });
  };
  const onClick = (event: MouseEvent<HTMLDivElement>) => {
    const box = event.target as HTMLInputElement;
    if (box.matches("input[data-task]")) {
      if (!onTask?.(Number(box.dataset.task), box.checked)) event.preventDefault();
      return;
    }
    const button = (event.target as Element).closest?.<HTMLElement>("[data-callout-title] > button");
    const body = button?.parentElement?.nextElementSibling;
    if (button && body instanceof HTMLElement) return foldCallout(button, body, !body.hidden);
    const link = (event.target as Element).closest?.("a");
    if (!link) return;
    event.preventDefault();
    follow(link);
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const link = (event.target as Element).closest?.("a[data-href], a[data-wiki]");
    if (!link || event.key !== "Enter") return;
    event.preventDefault();
    follow(link);
  };
  return (
    <section ref={scrollRef} className={s.preview} aria-label={label} tabIndex={tabIndex}>
      {error && (
        <p role="alert" className={s.previewError}>
          {error}
        </p>
      )}
      <div
        ref={host}
        data-preview=""
        className={callouts ? `${s.previewBody} ${c.callouts}` : s.previewBody}
        onClick={onClick}
        onKeyDown={onKeyDown}
      />
    </section>
  );
}
