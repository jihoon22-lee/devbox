import { type KeyboardEvent, type MouseEvent, type Ref, useLayoutEffect, useRef } from "react";
import type { RenderedNote } from "../../rpc/gen/rpc";
import { openExternal } from "../../shell/external";
import c from "./callouts.module.css";
import { afterHostFocus, type DatabaseSlot, placeDatabase } from "./database/slot";
import { dressCallouts, foldCallout } from "./dressCallouts";
import type { NoteLink } from "./linkTarget";
import s from "./preview.module.css";
import { readDiagrams } from "./readDiagrams";
import { liftMarks, type ReadBlock } from "./readMarks";
import { sections } from "./readSections";
import { readWindow, trackReadingEnd } from "./readWindow";
import { sanitizePreview } from "./safeHtml";

/** Shared inert HTML/Mermaid renderer; callers own data loading and relative links. */
export function RenderedPreview({
  result,
  checked,
  database,
  besideEditor = false,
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
  /** Successful edits since this HTML was drawn, keyed by the source bracket. */
  checked?: ReadonlyMap<number, boolean>;
  database?: DatabaseSlot;
  besideEditor?: boolean;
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
  /** Called before paint. Windowed blocks can still be detached here.
   * Call prepare(at) before measuring them, or wait until this callback returns. */
  onDrawn?(blocks: ReadBlock[], prepare?: (at: number) => void): void;
  scrollRef?: Ref<HTMLElement>;
}) {
  const host = useRef<HTMLDivElement>(null);
  const drawn = useRef(onDrawn);
  useLayoutEffect(() => {
    drawn.current = onDrawn;
  });
  const release = useRef<(() => void) | undefined>(undefined);
  useLayoutEffect(
    () => () => {
      release.current?.();
      release.current = undefined;
    },
    [],
  );
  const installed = useRef<RenderedNote | undefined>(undefined);
  const off = locked !== undefined || !onTask;
  const windowTasks = useRef<ReturnType<typeof readWindow>["setTasks"] | undefined>(undefined);
  const setBoxes = useRef<(node?: HTMLElement) => void>(() => {});
  useLayoutEffect(() => {
    setBoxes.current = (node) => {
      const disabled = off || installed.current !== result;
      if (!node && windowTasks.current) return windowTasks.current(!disabled, setBoxes.current);
      for (const box of (node ?? host.current)?.querySelectorAll<HTMLInputElement>("input[data-task]") ?? []) {
        if (box.closest("[data-database-host]")) continue;
        const done = installed.current === result ? checked?.get(Number(box.dataset.task)) : undefined;
        if (done !== undefined) box.checked = done;
        box.disabled = disabled;
        box.title = locked ?? "";
      }
    };
    setBoxes.current();
  }, [off, locked, result, checked]);
  useLayoutEffect(() => {
    const el = host.current;
    if (!el) return;
    let diagrams: ReturnType<typeof readDiagrams> | undefined;
    const draw = () => {
      el.removeAttribute("aria-busy");
      installed.current = undefined;
      release.current?.();
      release.current = undefined;
      if (!result) {
        el.replaceChildren();
        return;
      }
      const pieces = callouts && sections(result);
      const end = trackReadingEnd(el);
      const schedule = readDiagrams(el, result.mermaid, !!pieces, end);
      diagrams = schedule;
      if (pieces) {
        installed.current = result;
        const windowed = readWindow(
          el,
          result,
          pieces,
          dressCallouts,
          (node) => {
            setBoxes.current(node);
            return schedule.watch(node);
          },
          end,
        );
        windowTasks.current = windowed.setTasks;
        release.current = () => {
          windowTasks.current = undefined;
          windowed.stop();
        };
        // A database may have held focus across a lock change. Use the latest
        // settings before onDrawn can prepare the first window.
        setBoxes.current();
        drawn.current?.(windowed.marks, windowed.prepare);
        windowed.start();
        return;
      }
      const content = sanitizePreview(result.html);
      const blocks = liftMarks(content);
      if (callouts) dressCallouts(content);
      el.replaceChildren(content);
      installed.current = result;
      const stopEnd = end.watch();
      const releaseDatabase = database && placeDatabase(el, blocks, database, besideEditor);
      release.current = () => {
        stopEnd();
        releaseDatabase?.();
      };
      drawn.current?.(blocks);
      setBoxes.current();
      schedule.watch(el);
    };
    const placed = el.querySelector<HTMLElement>("[data-database-host]");
    if (placed?.contains(document.activeElement) && installed.current !== result) {
      el.setAttribute("aria-busy", "true");
      // A move invalidates the old path before its replacement is ready. Keep
      // the grid and its scroll position until blur, but hide the old pictures.
      if (!result) {
        for (const image of el.querySelectorAll("img")) {
          if (!placed.contains(image)) image.style.visibility = "hidden";
        }
      }
    }
    const cancel = afterHostFocus(placed ?? undefined, draw);
    return () => {
      diagrams?.stop();
      cancel();
    };
  }, [result, callouts, database, besideEditor]);
  const follow = (link: Element) => {
    // A focused database can keep the previous drawing on screen after a move.
    if (!result || installed.current !== result || !host.current?.contains(link)) return;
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
    if (box.closest("[data-database-host]")) return;
    if (box.matches("input[data-task]")) {
      if (
        off ||
        !result ||
        installed.current !== result ||
        !host.current?.contains(box) ||
        !onTask?.(Number(box.dataset.task), box.checked)
      )
        event.preventDefault();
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
    if ((event.target as Element).closest?.("[data-database-host]")) return;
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
