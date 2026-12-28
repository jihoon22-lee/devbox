import type { VirtualItem, Virtualizer } from "@tanstack/react-virtual";
import { chunkAt, insideOf, rowAt, topIn } from "./rowPlace";
import { lineInSource } from "./sourcePlace";

interface Line {
  position: number;
  /** Below the top of the row, or of the piece of its text. */
  offset: number;
  chunk?: HTMLElement;
  source?: number;
  /** Where it stands on the screen. */
  y: number;
}

/**
 * The line that must not move for the reader when a height changes. It is the one at the top of the
 * screen. But rows, and the pieces of a long answer, get their real height as they come on screen from
 * above: after a scroll upwards it is the one that was at the top before.
 */
export class ReadingLine {
  private top?: Line;
  /** The one that was at the top before, as long as it is on screen. */
  private kept?: Line;

  constructor(
    private readonly box: HTMLElement,
    private readonly virtual: Virtualizer<HTMLDivElement, HTMLDivElement>,
    private readonly find: (position: number) => VirtualItem | undefined,
  ) {}

  get position(): number | undefined {
    return (this.kept ?? this.top)?.position;
  }

  /** The line at the top now. */
  now(): Line | undefined {
    const { scrollTop } = this.box;
    const item = this.virtual.getVirtualItemForOffset(scrollTop);
    if (!item) return undefined;
    const position = item.key as number;
    const row = rowAt(this.box, position);
    const chunk = row ? chunkAt(row, scrollTop - item.start) : undefined;
    const source = !chunk && row?.querySelector<HTMLElement>("[data-source]");
    if (source) {
      const line = lineInSource(this.box, source);
      if (line) return { position, ...line, y: 0 };
    }
    return { position, offset: scrollTop - item.start - (chunk ? topIn(chunk) : 0), chunk, y: 0 };
  }

  /** The raw line has gained formatting. Let the list settle the actual chunk as on a return. */
  formatted() {
    // The old top can still be visible after a short upward scroll. Its distance from the new
    // top is not preserved when formatting changes the line height or hides a delimiter.
    const line = this.top?.source === undefined ? this.kept : this.top;
    if (line?.source === undefined || !rowAt(this.box, line.position)?.querySelector("[data-markdown]")) return;
    return { position: line.position, source: line.source, offset: line.offset - line.y };
  }

  take() {
    this.kept = undefined;
    this.top = this.now();
  }

  /** By how much the line moved on the screen. `undefined`: it is not in the list any more. */
  moved(): number | undefined {
    const line = this.kept ?? this.top;
    const y = line && this.whereIs(line);
    return y === undefined ? undefined : y - line!.y;
  }

  /** The list was scrolled so that the line stands where it stood. */
  putBack() {
    if (this.kept) this.top = this.now();
  }

  scrolled() {
    const y = this.top && this.whereIs(this.top);
    // Not by the reader: a height changed, and the list went with it.
    if (y !== undefined && Math.abs(y) < 1) return;
    this.kept = y !== undefined && y > 0 && y < this.box.clientHeight ? { ...this.top!, y } : undefined;
    this.top = this.now();
  }

  private whereIs({ position, offset, chunk, source }: Line): number | undefined {
    const item = this.find(position);
    if (!item || (chunk && !chunk.isConnected)) return undefined;
    if (source !== undefined) {
      const row = rowAt(this.box, position);
      const inside = row && insideOf(row, { source, offset });
      return inside == null ? undefined : item.start + inside - this.box.scrollTop;
    }
    return item.start + (chunk ? topIn(chunk) : 0) + offset - this.box.scrollTop;
  }
}
