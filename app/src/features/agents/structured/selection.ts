import type { Block } from "./model";

export type FieldBlock = Extract<Block, { kind: "choice" | "input" | "checkbox" }>;
export type FieldValue = FieldBlock["value"];
export type Edit = { value: FieldValue; include: boolean };
export type Edits = Map<string, Edit>;
export function field(block: Block): block is FieldBlock {
  return block.kind === "input" || block.kind === "choice" || block.kind === "checkbox";
}

// Never serialize a component, bound model, action context, unselected label or raw response.
export function selectionText(blocks: ReadonlyMap<string, Block>, edits: Edits, event?: string): string | null {
  const fields = [];
  for (const [id, block] of blocks) {
    const edit = edits.get(id);
    if (!field(block) || !edit?.include) continue;
    fields.push({ id, value: edit.value });
  }
  return event || fields.length ? JSON.stringify({ event, fields }, null, 2) : null;
}
