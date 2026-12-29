import type { ChatTimeline, ResumeText, TimelineItem } from "../../../rpc/gen/rpc";

// Only a daemon that understands resume issues a continuation. Cards, tools and
// older daemons keep their ordinary full-row path.
const text = ({ body }: TimelineItem) =>
  body.kind === "answer" || body.kind === "thinking" || body.kind === "plan" ? body : undefined;

/** An uncommitted cut has the same live series and part, but not the
 * same text. Compare the actual strings without serializing both rows. */
export function sameSeries(a: TimelineItem, b: TimelineItem) {
  const before = text(a);
  const after = text(b);
  return a.continuation === b.continuation && !!before && before.kind === after?.kind && before.text === after.text;
}

const encoder = new TextEncoder();
// The daemon stores the last 64 boundaries, numbered as u32 (chat/text_resume.rs).
const RECENT_PARTS = 64;
const validPart = (part: number) => Number.isInteger(part) && part >= 0 && part <= 0xffff_ffff;
// Rows are immutable. Keep only a number for a row that has already been
// resumed. Live text that has never needed a cursor pays no encoding cost.
const sizes = new WeakMap<TimelineItem, number>();

function size(row: TimelineItem, value: string) {
  let bytes = sizes.get(row);
  if (bytes === undefined) {
    bytes = encoder.encode(value).length;
    sizes.set(row, bytes);
  }
  return bytes;
}

export function appendedRow(before: TimelineItem, next: TimelineItem, suffix: string): TimelineItem {
  const bytes = sizes.get(before);
  // Rust text fragments only end at a Unicode scalar boundary.
  if (bytes !== undefined) sizes.set(next, bytes + encoder.encode(suffix).length);
  return next;
}

export function cursors(rows: TimelineItem[]): ResumeText[] {
  const resume: ResumeText[] = [];
  for (const row of rows) {
    const body = text(row);
    if (row.open && row.continuation && body)
      resume.push({
        position: row.position,
        part: row.part,
        bytes: size(row, body.text),
        continuation: row.continuation,
      });
    if (resume.length === 16) break;
  }
  return resume;
}

/** Reassemble before publishing any part of a page. A failed comparison
 * asks for one ordinary snapshot, never a second append or a partial row. */
export function restored(page: ChatTimeline, rows: TimelineItem[], resume: ResumeText[]): ChatTimeline | undefined {
  if (!page.items.some((row) => row.afterPart !== undefined)) return page;
  const held = new Map(rows.map((row) => [row.position, row]));
  const items: TimelineItem[] = [];
  for (const row of page.items) {
    if (row.afterPart === undefined) {
      items.push(row);
      continue;
    }
    const { afterPart, ...item } = row;
    const before = held.get(item.position);
    const cursor = resume.find((r) => r.position === item.position);
    const prefix = before && text(before);
    const suffix = text(item);
    if (
      !before?.open ||
      !item.open ||
      !prefix ||
      !suffix ||
      prefix.kind !== suffix.kind ||
      !item.continuation ||
      before.continuation !== item.continuation ||
      !cursor ||
      cursor.continuation !== item.continuation ||
      cursor.part !== afterPart ||
      cursor.bytes !== size(before, prefix.text) ||
      before.turn !== item.turn ||
      before.part !== afterPart ||
      !validPart(afterPart) ||
      !validPart(item.part) ||
      item.part < afterPart ||
      item.part - afterPart > RECENT_PARTS ||
      (item.part === afterPart && suffix.text)
    )
      return;
    held.delete(item.position);
    const next = { ...item, body: { ...suffix, text: prefix.text + suffix.text } };
    items.push(appendedRow(before, next, suffix.text));
  }
  return { ...page, items };
}
